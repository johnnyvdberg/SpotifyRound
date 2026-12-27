//! The diagnostic run: a tap on "Run diagnostics" in the screensaver
//! chooser sends the visualizer thread through every scene, and in each
//! through everything it shows (`Visual::diagnose`: the Earth round its
//! turn, every sea of the Nautilus' circuit, every stretch of a solar tour,
//! every encounter, a starbase visit, a world of each kind). At each step
//! it waits for the scene to finish loading, then draws a run of frames one
//! at a time, each waited for on the GPU, and keeps their timings. The
//! report goes to `diagnostics/` beside the config file: a JSON file with
//! the machine's state and every step's figures, and a CSV of the steps to
//! sort and chart.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::Serialize;

/// Frames drawn and timed at each step, and frames drawn first, untimed,
/// so the step's first frames (new pipelines, uploads) are not its figures.
pub const FRAMES: usize = 120;
pub const WARM_FRAMES: usize = 10;
/// Longest a step waits for its scene to finish loading.
pub const LOAD_LIMIT: Duration = Duration::from_secs(90);
/// A frame's budget at the display's 60 Hz, in ms.
pub const BUDGET_MS: f32 = 1000.0 / 60.0;

/// What started a run: where its report goes.
#[derive(Clone, Debug)]
pub struct Request {
    pub dir: PathBuf,
}

/// The diagnostics folder beside the config file at `config`.
pub fn folder_for(config: &Path) -> PathBuf {
    config
        .parent()
        .map_or_else(|| PathBuf::from("diagnostics"), |dir| dir.join("diagnostics"))
}

/// Figures over a run of frame times, ms.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Spread {
    pub mean: f32,
    pub p50: f32,
    pub p95: f32,
    pub p99: f32,
    pub max: f32,
}

impl Spread {
    pub fn of(times: &[f32]) -> Self {
        if times.is_empty() {
            return Self::default();
        }
        let mut sorted = times.to_vec();
        sorted.sort_by(f32::total_cmp);
        let at = |q: f32| sorted[((sorted.len() - 1) as f32 * q).round() as usize];
        Self {
            mean: sorted.iter().sum::<f32>() / sorted.len() as f32,
            p50: at(0.5),
            p95: at(0.95),
            p99: at(0.99),
            max: *sorted.last().unwrap_or(&0.0),
        }
    }
}

/// One step's figures.
#[derive(Clone, Debug, Serialize)]
pub struct Step {
    pub scene: String,
    pub label: String,
    /// How long it took to load (maps, starfields) before the timed frames,
    /// and how many frames were drawn meanwhile.
    pub load_ms: f32,
    pub load_frames: usize,
    pub frames: usize,
    /// The thread's time recording and submitting a frame.
    pub cpu_ms: Spread,
    /// A frame from the start of its recording until the GPU is done with
    /// it: drawn one at a time, the most a frame can take.
    pub frame_ms: Spread,
    /// The GPU's own time a frame, where the adapter reports it (the V3D's
    /// busy counters, or timer queries).
    pub gpu_ms: Option<f32>,
    /// Frames over the 60 Hz budget, and over two of it.
    pub over_budget: usize,
    pub over_double: usize,
    /// Where the scene was, in its own words.
    pub place: String,
}

/// The machine while the run went on.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Machine {
    pub adapter: String,
    pub cpu: String,
    pub kernel: String,
    pub temperature_c: Option<f32>,
    pub cpu_mhz: Option<f32>,
    pub throttled: Option<String>,
}

impl Machine {
    pub fn now(adapter: &str) -> Self {
        let read = |path: &str| std::fs::read_to_string(path).ok().map(|s| s.trim().to_owned());
        let cpu = read("/proc/cpuinfo")
            .and_then(|info| {
                info.lines()
                    .find(|l| l.starts_with("Model") || l.starts_with("model name"))
                    .and_then(|l| l.split(':').nth(1))
                    .map(|s| s.trim().to_owned())
            })
            .unwrap_or_default();
        Self {
            adapter: adapter.to_owned(),
            cpu,
            kernel: read("/proc/sys/kernel/osrelease").unwrap_or_default(),
            temperature_c: read("/sys/class/thermal/thermal_zone0/temp")
                .and_then(|t| t.parse::<f32>().ok())
                .map(|t| t / 1000.0),
            cpu_mhz: read("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq")
                .and_then(|f| f.parse::<f32>().ok())
                .map(|f| f / 1000.0),
            // The firmware's throttling flags, where the Pi exposes them.
            throttled: read("/sys/devices/platform/soc/soc:firmware/get_throttled"),
        }
    }
}

/// A whole run.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Report {
    pub started_unix: u64,
    pub seconds: f32,
    pub before: Machine,
    pub after: Machine,
    pub steps: Vec<Step>,
    /// Each scene over all its steps: the mean frame and its worst.
    pub scenes: Vec<SceneSummary>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SceneSummary {
    pub scene: String,
    pub steps: usize,
    pub frame_ms_mean: f32,
    pub frame_ms_worst_p95: f32,
    pub worst_step: String,
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Report {
    /// The per-scene summaries, from the steps.
    pub fn summarise(&mut self) {
        let mut scenes: Vec<String> = Vec::new();
        for s in &self.steps {
            if !scenes.contains(&s.scene) {
                scenes.push(s.scene.clone());
            }
        }
        self.scenes = scenes
            .into_iter()
            .map(|scene| {
                let steps: Vec<&Step> = self.steps.iter().filter(|s| s.scene == scene).collect();
                let worst = steps
                    .iter()
                    .max_by(|a, b| a.frame_ms.p95.total_cmp(&b.frame_ms.p95))
                    .copied();
                SceneSummary {
                    scene,
                    steps: steps.len(),
                    frame_ms_mean: steps.iter().map(|s| s.frame_ms.mean).sum::<f32>()
                        / steps.len().max(1) as f32,
                    frame_ms_worst_p95: worst.map_or(0.0, |s| s.frame_ms.p95),
                    worst_step: worst.map_or_else(String::new, |s| s.label.clone()),
                }
            })
            .collect();
    }

    /// The steps as CSV, a row each.
    pub fn csv(&self) -> String {
        let mut out = String::from(
            "scene,label,load_ms,load_frames,frames,cpu_mean,cpu_p95,cpu_max,frame_mean,frame_p50,frame_p95,frame_p99,frame_max,gpu_ms,over_budget,over_double,place\n",
        );
        let quote = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
        for s in &self.steps {
            out.push_str(&format!(
                "{},{},{:.1},{},{},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{},{},{},{}\n",
                quote(&s.scene),
                quote(&s.label),
                s.load_ms,
                s.load_frames,
                s.frames,
                s.cpu_ms.mean,
                s.cpu_ms.p95,
                s.cpu_ms.max,
                s.frame_ms.mean,
                s.frame_ms.p50,
                s.frame_ms.p95,
                s.frame_ms.p99,
                s.frame_ms.max,
                s.gpu_ms.map_or_else(String::new, |g| format!("{g:.2}")),
                s.over_budget,
                s.over_double,
                quote(&s.place),
            ));
        }
        out
    }

    /// Write `diag-<unix>.json` and `.csv` into `dir`; the JSON's path.
    pub fn write(&self, dir: &Path) -> Result<PathBuf> {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let stem = dir.join(format!("diag-{}", self.started_unix));
        let json = stem.with_extension("json");
        std::fs::write(&json, serde_json::to_string_pretty(self)?)
            .with_context(|| format!("writing {}", json.display()))?;
        let csv = stem.with_extension("csv");
        std::fs::write(&csv, self.csv()).with_context(|| format!("writing {}", csv.display()))?;
        Ok(json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreads_rank_their_frames() {
        let times: Vec<f32> = (1..=100).map(|t| t as f32).collect();
        let s = Spread::of(&times);
        assert_eq!(s.mean, 50.5);
        assert_eq!(s.max, 100.0);
        assert!((s.p50 - 50.5).abs() <= 1.0);
        assert!((s.p95 - 95.0).abs() <= 1.0);
        assert_eq!(Spread::of(&[]), Spread::default());
    }

    #[test]
    fn a_report_summarises_and_writes() {
        let step = |scene: &str, label: &str, p95: f32| Step {
            scene: scene.into(),
            label: label.into(),
            load_ms: 1.0,
            load_frames: 1,
            frames: 2,
            cpu_ms: Spread::default(),
            frame_ms: Spread {
                mean: p95 / 2.0,
                p95,
                ..Spread::default()
            },
            gpu_ms: None,
            over_budget: 0,
            over_double: 0,
            place: "a \"quoted\" place".into(),
        };
        let mut report = Report {
            started_unix: 7,
            steps: vec![step("Solar", "a", 10.0), step("Solar", "b", 30.0), step("Globe", "c", 5.0)],
            ..Report::default()
        };
        report.summarise();
        assert_eq!(report.scenes.len(), 2);
        assert_eq!(report.scenes[0].worst_step, "b");
        let csv = report.csv();
        assert_eq!(csv.lines().count(), 4);
        assert!(csv.contains("\"a \"\"quoted\"\" place\""));
        let dir = std::env::temp_dir().join(format!("spotify-round-diag-{}", std::process::id()));
        let json = report.write(&dir).expect("written");
        assert!(json.is_file() && json.with_extension("csv").is_file());
        std::fs::remove_dir_all(&dir).ok();
    }
}
