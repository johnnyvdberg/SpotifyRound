//! The benchmark: "Run benchmark" in the screensaver chooser sends the
//! visualizer thread through every scene, and in each through everything it
//! shows (`Visual::diagnose`): the Earth round its turn, every sea of the
//! Nautilus' circuit, every stretch of a solar tour and every stage of a
//! starbase visit, every encounter, a world of each kind, every target of
//! the observatory, every slide under each of the microscope's
//! objectives and every weather through the porthole. Every step is a fixed
//! moment of a fixed seed, so two runs draw the same frames and their figures can be set side by side.
//!
//! How a step is timed, so its figures are the scene's own:
//!
//! - It is loaded first (maps, starfields, meshes: `Visual::loading`) and
//!   warmed (`WARM_FRAMES`, new pipelines and uploads), those frames shown so
//!   the run can be watched; how long that took is its `load_ms`.
//! - Then the HUD is cleared and nothing more is shown until the step is
//!   done, so the UI does not redraw over it; `FRAMES` frames are drawn one at
//!   a time, each waited for on the GPU before the next is begun, so nothing
//!   of one frame overlaps another.
//! - Each frame: the thread's time recording it (`cpu_ms`), the time from
//!   its submission to the GPU being done (`gpu_done_ms`, which on the Pi
//!   includes the queue's handover to the UI thread), and the two together
//!   (`frame_ms`); every frame's raw figures are kept.
//! - Then, if a frame took half the budget or more (below that there is room
//!   for the UI, whatever it draws), the step is played as the app plays it:
//!   the frames shown at the display's pace, two in flight, the HUD up and,
//!   where the step asks, the panel a long press opens (`Visual::panel`). The
//!   rate it keeps is `live_fps`, what the frame-rate readout would say, and
//!   the GPU's time a frame, the UI's share in it, `live_gpu_ms`.
//! - The V3D's own engine counters over the step (`gpu_stats`): binning
//!   (geometry) and render (pixels) busy time a frame. Timer queries where
//!   the adapter has them instead (`gpu_timer_ms`, with
//!   `SPOTIFY_ROUND_PROFILE=1`; only the Nautilus draws in a profiled pass,
//!   so it is empty for the other scenes).
//! - The SoC's temperature, clocks and throttling at each step, to tell a
//!   slow step from a hot or throttled machine.
//! - A baseline before the first step: the GPU busy time a second with no
//!   scene drawing, the UI's own share, to subtract.
//!
//! The report goes to `diagnostics/` beside the config file: a JSON file of
//! everything and a CSV of the steps. While it runs, Tracy and a CPU sampler
//! profile the app (`profiling`): the flame graph and folded stacks go beside
//! the report (`profile`), and Tracy sees every span as it happens.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::Serialize;

/// Frames timed at each step, and drawn untimed first.
pub const FRAMES: usize = 60;
pub const WARM_FRAMES: usize = 8;
/// Frames of a step played as the app plays it, and played first uncounted.
pub const LIVE_FRAMES: usize = 40;
pub const LIVE_WARM: usize = 6;
/// Longest a step waits for its scene to finish loading.
pub const LOAD_LIMIT: Duration = Duration::from_secs(90);
/// A frame's budget at the display's 60 Hz, in ms.
pub const BUDGET_MS: f32 = 1000.0 / 60.0;
/// The seed every scene is drawn with: the same visit every run.
pub const SEED: u64 = 0x5eed_2026;
/// The report's layout, raised when a field changes meaning.
pub const FORMAT: u32 = 4;

/// How long a run nobody watches waits, the scenes built, before it begins:
/// for what start-up left behind (shaders compiling, meshes loading, the
/// window's fade) to be over.
pub const SETTLE: Duration = Duration::from_secs(8);

/// What started a run: where its report goes, and, for one from the command
/// line (`spotify-round benchmark`), whom to tell how it ended.
#[derive(Clone, Debug)]
pub struct Request {
    pub dir: PathBuf,
    pub done: Option<std::sync::mpsc::Sender<Outcome>>,
}

/// How a run ended: its report, if it could be written, and whether it was
/// stopped before its end.
#[derive(Clone, Debug)]
pub struct Outcome {
    pub report: Option<PathBuf>,
    pub aborted: bool,
}

/// The diagnostics folder beside the config file at `config`.
pub fn folder_for(config: &Path) -> PathBuf {
    config.parent().map_or_else(
        || PathBuf::from("diagnostics"),
        |dir| dir.join("diagnostics"),
    )
}

/// Figures over a run of times, ms.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Spread {
    pub mean: f32,
    pub min: f32,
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
            min: sorted[0],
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
    /// Its place among the scene's steps, and what it shows.
    pub index: usize,
    pub label: String,
    /// The scene's clock at its first timed frame.
    pub clock: f64,
    pub load_ms: f32,
    pub load_frames: usize,
    /// Whether it was still loading when `LOAD_LIMIT` ran out.
    pub load_timed_out: bool,
    pub frames: usize,
    pub cpu_ms: Spread,
    pub gpu_done_ms: Spread,
    pub frame_ms: Spread,
    /// Frames the GPU had not finished within its timeout.
    pub gpu_timeouts: usize,
    /// The V3D's binning and render engines' busy time a frame.
    pub gpu_bin_ms: Option<f32>,
    pub gpu_render_ms: Option<f32>,
    /// Timer queries' GPU time, the median of the step's frames, where the
    /// adapter has them and the scene draws in a profiled pass (the
    /// Nautilus); `None` otherwise, never another step's.
    pub gpu_timer_ms: Option<f32>,
    /// Played as the app plays it, UI and all: the frame rate, and the V3D's
    /// render engine's time a frame. `None` where the step was not (a frame
    /// under half the budget).
    pub live_fps: Option<f32>,
    pub live_gpu_ms: Option<f32>,
    pub over_budget: usize,
    pub over_double: usize,
    pub place: String,
    pub machine: Clocks,
    /// Every timed frame's figures, in order.
    pub raw_cpu_ms: Vec<f32>,
    pub raw_gpu_done_ms: Vec<f32>,
    pub raw_frame_ms: Vec<f32>,
}

/// The SoC's state, where the machine shows it (a Pi does).
#[derive(Clone, Debug, Default, Serialize)]
pub struct Clocks {
    pub temperature_c: Option<f32>,
    pub cpu_mhz: Option<f32>,
    pub v3d_mhz: Option<f32>,
    pub core_mhz: Option<f32>,
    /// The firmware's throttling flags (`vcgencmd get_throttled`).
    pub throttled: Option<String>,
}

fn read(path: &str) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_owned())
}

/// `vcgencmd`'s answer, where it is installed.
fn vcgencmd(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("vcgencmd")
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// `frequency(46)=960000000` in MHz.
fn hertz(answer: Option<String>) -> Option<f32> {
    let value: f32 = answer?.rsplit('=').next()?.parse().ok()?;
    Some(value / 1e6)
}

impl Clocks {
    pub fn now() -> Self {
        Self {
            temperature_c: read("/sys/class/thermal/thermal_zone0/temp")
                .and_then(|t| t.parse::<f32>().ok())
                .map(|t| t / 1000.0),
            cpu_mhz: read("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq")
                .and_then(|f| f.parse::<f32>().ok())
                .map(|f| f / 1000.0),
            v3d_mhz: hertz(vcgencmd(&["measure_clock", "v3d"])),
            core_mhz: hertz(vcgencmd(&["measure_clock", "core"])),
            throttled: vcgencmd(&["get_throttled"])
                .and_then(|t| t.rsplit('=').next().map(str::to_owned)),
        }
    }
}

/// The machine the run went on.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Machine {
    pub adapter: String,
    pub cpu: String,
    pub kernel: String,
    pub cpu_governor: Option<String>,
    pub app_version: String,
    /// Whether the binary had debug assertions (a debug build's figures
    /// are not the app's).
    pub debug_build: bool,
    /// Whether the V3D's engine counters were readable.
    pub gpu_stats: bool,
    pub timer_queries: bool,
}

impl Machine {
    pub fn now(adapter: &str, timer_queries: bool) -> Self {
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
            cpu_governor: read("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor"),
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            debug_build: cfg!(debug_assertions),
            gpu_stats: crate::gpu::engine_busy().is_some(),
            timer_queries,
        }
    }
}

/// The GPU's busy time a second with no scene drawing: the UI's own share
/// of what the counters read during a step.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Baseline {
    pub bin_ms_per_s: Option<f32>,
    pub render_ms_per_s: Option<f32>,
}

/// A whole run.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Report {
    pub format: u32,
    pub started_unix: u64,
    pub seconds: f32,
    pub seed: u64,
    pub frames_per_step: usize,
    pub warm_frames: usize,
    /// Whether the run was stopped before its end (the visualizer closed).
    pub aborted: bool,
    /// The CPU profile written beside the report (`profiling`): a flame
    /// graph and folded stacks; empty without the `profiling` feature.
    pub profile: Vec<String>,
    pub machine: Machine,
    pub before: Clocks,
    pub after: Clocks,
    pub idle: Baseline,
    pub scenes: Vec<SceneSummary>,
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SceneSummary {
    pub scene: String,
    pub steps: usize,
    pub load_ms_total: f32,
    pub frame_ms_mean: f32,
    pub frame_ms_worst_p95: f32,
    pub worst_step: String,
    pub over_budget_share: f32,
    /// The lowest `live_fps`, and its step.
    pub live_fps_lowest: Option<f32>,
    pub live_lowest_step: String,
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
                let slowest = steps
                    .iter()
                    .filter_map(|s| Some((s.live_fps?, s.label.as_str())))
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                let frames: usize = steps.iter().map(|s| s.frames).sum();
                SceneSummary {
                    scene,
                    steps: steps.len(),
                    load_ms_total: steps.iter().map(|s| s.load_ms).sum(),
                    frame_ms_mean: steps.iter().map(|s| s.frame_ms.mean).sum::<f32>()
                        / steps.len().max(1) as f32,
                    frame_ms_worst_p95: worst.map_or(0.0, |s| s.frame_ms.p95),
                    worst_step: worst.map_or_else(String::new, |s| s.label.clone()),
                    over_budget_share: steps.iter().map(|s| s.over_budget).sum::<usize>() as f32
                        / frames.max(1) as f32,
                    live_fps_lowest: slowest.map(|s| s.0),
                    live_lowest_step: slowest.map_or_else(String::new, |s| s.1.to_owned()),
                }
            })
            .collect();
    }

    /// The steps as CSV, a row each.
    pub fn csv(&self) -> String {
        let mut out = String::from(
            "scene,index,label,clock,load_ms,load_timed_out,frames,cpu_mean,cpu_p95,gpu_done_mean,gpu_done_p95,frame_mean,frame_p50,frame_p95,frame_p99,frame_max,gpu_bin_ms,gpu_render_ms,gpu_timer_ms,live_fps,live_gpu_ms,over_budget,over_double,gpu_timeouts,temperature_c,cpu_mhz,v3d_mhz,throttled,place\n",
        );
        let quote = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
        let opt = |v: Option<f32>| v.map_or_else(String::new, |v| format!("{v:.2}"));
        for s in &self.steps {
            out.push_str(&format!(
                "{},{},{},{:.2},{:.1},{},{},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
                quote(&s.scene),
                s.index,
                quote(&s.label),
                s.clock,
                s.load_ms,
                s.load_timed_out,
                s.frames,
                s.cpu_ms.mean,
                s.cpu_ms.p95,
                s.gpu_done_ms.mean,
                s.gpu_done_ms.p95,
                s.frame_ms.mean,
                s.frame_ms.p50,
                s.frame_ms.p95,
                s.frame_ms.p99,
                s.frame_ms.max,
                opt(s.gpu_bin_ms),
                opt(s.gpu_render_ms),
                opt(s.gpu_timer_ms),
                opt(s.live_fps),
                opt(s.live_gpu_ms),
                s.over_budget,
                s.over_double,
                s.gpu_timeouts,
                opt(s.machine.temperature_c),
                opt(s.machine.cpu_mhz),
                opt(s.machine.v3d_mhz),
                quote(s.machine.throttled.as_deref().unwrap_or("")),
                quote(&s.place),
            ));
        }
        out
    }

    /// Write `bench-<unix>.json` and `.csv` into `dir`; the JSON's path.
    pub fn write(&self, dir: &Path) -> Result<PathBuf> {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let stem = dir.join(format!("bench-{}", self.started_unix));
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
        assert_eq!((s.min, s.max), (1.0, 100.0));
        assert!((s.p50 - 50.5).abs() <= 1.0);
        assert!((s.p95 - 95.0).abs() <= 1.0);
        assert_eq!(Spread::of(&[]), Spread::default());
    }

    #[test]
    fn clock_answers_read_as_megahertz() {
        assert_eq!(hertz(Some("frequency(46)=960000000".into())), Some(960.0));
        assert_eq!(hertz(Some("nonsense".into())), None);
        assert_eq!(hertz(None), None);
    }

    #[test]
    fn a_report_summarises_and_writes() {
        let step = |scene: &str, label: &str, p95: f32| Step {
            scene: scene.into(),
            index: 0,
            label: label.into(),
            clock: 0.0,
            load_ms: 1.0,
            load_frames: 1,
            load_timed_out: false,
            frames: 2,
            cpu_ms: Spread::default(),
            gpu_done_ms: Spread::default(),
            frame_ms: Spread {
                mean: p95 / 2.0,
                p95,
                ..Spread::default()
            },
            gpu_timeouts: 0,
            gpu_bin_ms: None,
            gpu_render_ms: Some(3.0),
            gpu_timer_ms: None,
            live_fps: (scene == "Solar").then_some(600.0 / p95),
            live_gpu_ms: None,
            over_budget: 1,
            over_double: 0,
            place: "a \"quoted\" place".into(),
            machine: Clocks::default(),
            raw_cpu_ms: vec![1.0, 2.0],
            raw_gpu_done_ms: vec![1.0, 2.0],
            raw_frame_ms: vec![2.0, 4.0],
        };
        let mut report = Report {
            started_unix: 7,
            steps: vec![
                step("Solar", "a", 10.0),
                step("Solar", "b", 30.0),
                step("Globe", "c", 5.0),
            ],
            ..Report::default()
        };
        report.summarise();
        assert_eq!(report.scenes.len(), 2);
        assert_eq!(report.scenes[0].worst_step, "b");
        assert_eq!(report.scenes[0].over_budget_share, 0.5);
        assert_eq!(report.scenes[0].live_fps_lowest, Some(20.0));
        assert_eq!(report.scenes[0].live_lowest_step, "b");
        assert_eq!(report.scenes[1].live_fps_lowest, None);
        let csv = report.csv();
        assert_eq!(csv.lines().count(), 4);
        let commas = |line: &str| line.matches(',').count();
        assert!(
            csv.lines()
                .all(|l| commas(l) == commas(csv.lines().next().unwrap()))
        );
        assert!(csv.contains("\"a \"\"quoted\"\" place\""));
        let dir = std::env::temp_dir().join(format!("spotify-round-bench-{}", std::process::id()));
        let json = report.write(&dir).expect("written");
        assert!(json.is_file() && json.with_extension("csv").is_file());
        std::fs::remove_dir_all(&dir).ok();
    }
}
