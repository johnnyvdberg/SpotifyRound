//! The idle visualizer's scene registry.
//!
//! A scene owns its GPU resources and draws one frame at a time. The thread in
//! [`spawn`] picks whichever scene the controller selected, renders it at the
//! panel's refresh rate and hands the frame to Slint as a texture.
//!
//! Adding another visualisation is deliberately small: implement [`Visual`],
//! add a variant to [`Scene`] and return it from [`Scene::build`]. The UI keeps a
//! single image and a scene index, so it needs no knowledge of the scene itself.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use rand::RngCore as _;
use slint::ComponentHandle as _;
use slint::wgpu_30::wgpu;

use crate::dive3d::Nautilus;
use crate::globe::Globe;
use crate::gpu::Graphics;
use crate::microscope::Microscope;
use crate::observatory::Observatory;
use crate::porthole::Porthole;
use crate::solar::console::Console;
use crate::solar::labels::BodyLabel;
use crate::solar::{Hud, Solar};
use crate::ui::{AppWindow, WindowExt};

/// Render targets per scene. Each scene rotates through this many textures so the
/// frame Slint is drawing is never the one being written.
pub(crate) const SLOTS: usize = 3;
const FPS: u64 = crate::app::TARGET_FPS;

/// What sets the rate the visualizer renders at (`SPOTIFY_ROUND_PACE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pacing {
    /// A CPU timer at exactly `TARGET_FPS`: the default.
    Timer,
    /// The display: the next frame is rendered when the UI thread has taken
    /// the last one. The UI shows a new image at most once per refresh and
    /// takes the next as that refresh ends, so the rate is the panel's own
    /// (60.07 Hz on the Pi's 1280x1112 mode, where a 60.00 Hz timer falls a
    /// frame behind every 14 s: one frame shown twice).
    Display,
}

impl Pacing {
    fn from_env() -> Self {
        match std::env::var("SPOTIFY_ROUND_PACE") {
            Ok(v) if v.eq_ignore_ascii_case("display") => Pacing::Display,
            _ => Pacing::Timer,
        }
    }
}

/// One refresh in how many gets a new frame of a scene that is covered
/// (`WindowExt::scene_covered`): enough for what little shows of it to move, and
/// the GPU left to what covers it.
const COVERED: u32 = 6;

/// How the UI thread takes the visualizer's frames: a count the render thread
/// can wait on, and the gaps between takes, which show a frame shown twice
/// (a gap of two refreshes) or one that was never shown (two takes in one).
#[derive(Default)]
struct Takes {
    count: Mutex<u64>,
    changed: Condvar,
    last: Mutex<Option<Instant>>,
    short_gaps: AtomicU32,
    long_gaps: AtomicU32,
    takes: AtomicU32,
}

impl Takes {
    /// Called on the UI thread as it shows a frame.
    fn record(&self) {
        let now = Instant::now();
        if let Some(before) = self.last.lock().unwrap().replace(now) {
            let gap = now.duration_since(before);
            if gap < Duration::from_millis(10) {
                self.short_gaps.fetch_add(1, Ordering::Relaxed);
            } else if gap > Duration::from_millis(25) {
                self.long_gaps.fetch_add(1, Ordering::Relaxed);
            }
        }
        self.takes.fetch_add(1, Ordering::Relaxed);
        *self.count.lock().unwrap() += 1;
        self.changed.notify_all();
    }

    /// Wait until `n` frames have been taken, or `timeout` has passed (a UI
    /// that stopped drawing must not stop the scene for good).
    fn wait_for(&self, n: u64, timeout: Duration) {
        let count = self.count.lock().unwrap();
        let _ = self
            .changed
            .wait_timeout_while(count, timeout, |taken| *taken < n);
    }

    /// Takes, gaps under 10 ms and gaps over 25 ms since the last call.
    fn drain(&self) -> (u32, u32, u32) {
        (
            self.takes.swap(0, Ordering::Relaxed),
            self.short_gaps.swap(0, Ordering::Relaxed),
            self.long_gaps.swap(0, Ordering::Relaxed),
        )
    }
}

/// The porthole's barometer and logbook: each weather in turn, the one the
/// ship is in, and the log, a `(ship's time, entry)` a line, oldest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Barometer {
    pub weathers: Vec<WeatherRow>,
    pub here: usize,
    pub log: Vec<(String, String)>,
}

/// A weather on the barometer: its name, when it next comes in words, and
/// in how many stops (0 the one the ship is in; none if not in the days
/// ahead).
#[derive(Clone, Debug, PartialEq)]
pub struct WeatherRow {
    pub name: String,
    pub when: String,
    pub ahead: Option<i64>,
}

/// One visualisation that can take over the idle screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    Globe,
    /// The Nautilus' voyage, seen through its salon window.
    Nautilus,
    /// A grand tour of invented star systems, with hyperjumps between them.
    Solar,
    /// A night at the telescope, through its eyepiece.
    Observatory,
    /// Slides of pond life under a microscope.
    Microscope,
    /// The sea and the sky through a ship's porthole, over a day.
    Porthole,
}

impl Scene {
    pub const ALL: [Scene; 6] = [
        Scene::Globe,
        Scene::Nautilus,
        Scene::Solar,
        Scene::Observatory,
        Scene::Microscope,
        Scene::Porthole,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    /// The size the UI should draw the frame at. The globe leaves room for its
    /// atmosphere; the Nautilus' sea fills the panel.
    pub fn size(self) -> f32 {
        match self {
            Scene::Globe => crate::globe::SIZE as f32,
            Scene::Nautilus => crate::dive3d::SIZE as f32,
            Scene::Solar => crate::solar::SIZE as f32,
            Scene::Observatory => crate::observatory::SIZE as f32,
            Scene::Microscope => crate::microscope::SIZE as f32,
            Scene::Porthole => crate::porthole::SIZE as f32,
        }
    }

    fn build(self, gpu: &Graphics) -> Result<Box<dyn Visual>> {
        let scene: Box<dyn Visual> = match self {
            Scene::Globe => Box::new(Globe::new(gpu)?),
            Scene::Nautilus => Box::new(Nautilus::new(gpu)?),
            Scene::Solar => Box::new(Solar::new(gpu)?),
            Scene::Observatory => Box::new(Observatory::new(gpu)?),
            Scene::Microscope => Box::new(Microscope::new(gpu)?),
            Scene::Porthole => Box::new(Porthole::new(gpu)?),
        };
        // Its pipelines compiled: keep them for the next start.
        gpu.save_pipeline_cache();
        Ok(scene)
    }

    /// The scene named by `SPOTIFY_ROUND_SCENE` (`globe`, `nautilus`, `solar`,
    /// `observatory`, `microscope` or `porthole`), which
    /// then shows from the start and stays: a fixed load for measuring one
    /// scene, together with `SPOTIFY_ROUND_FULL_SPEED`.
    pub fn forced() -> Option<Self> {
        static FORCED: std::sync::OnceLock<Option<Scene>> = std::sync::OnceLock::new();
        *FORCED.get_or_init(|| {
            match std::env::var("SPOTIFY_ROUND_SCENE")
                .ok()?
                .to_ascii_lowercase()
                .as_str()
            {
                "globe" => Some(Scene::Globe),
                "nautilus" => Some(Scene::Nautilus),
                "solar" => Some(Scene::Solar),
                "observatory" => Some(Scene::Observatory),
                "microscope" => Some(Scene::Microscope),
                "porthole" => Some(Scene::Porthole),
                other => {
                    tracing::warn!(scene = other, "SPOTIFY_ROUND_SCENE names no scene");
                    None
                }
            }
        })
    }

    /// Pick at random from the scenes whose renderer came up. `available` is the
    /// bit mask published by [`spawn`]; an empty mask falls back to the first
    /// scene so a very early request still has something to show.
    pub fn random(available: u64) -> Self {
        if let Some(scene) = Self::forced() {
            return scene;
        }
        let mask = if Self::ALL.len() >= 64 {
            available
        } else {
            available & ((1u64 << Self::ALL.len()) - 1)
        };
        // Nothing built yet (the first minute after start-up): any scene,
        // which is then built first while the screen says it is starting.
        let mask = if mask == 0 {
            (1u64 << Self::ALL.len().min(63)) - 1
        } else {
            mask
        };
        let count = mask.count_ones();
        let mut roll = rand::rng().next_u32() % count;
        for scene in Self::ALL {
            if mask & (1 << scene.index()) != 0 {
                if roll == 0 {
                    return scene;
                }
                roll -= 1;
            }
        }
        Self::ALL[0]
    }
}

/// A scene's rendering interface. The display thread only ever calls these.
pub(crate) trait Visual: Send {
    fn render(&mut self, gpu: &Graphics, seconds: f64, seed: u64, frame: usize) -> Result<()>;
    fn texture(&self, frame: usize) -> wgpu::Texture;
    /// Go by the porthole's settings from here on. Only the porthole does.
    fn configure(&mut self, _settings: &crate::porthole::settings::Settings) {}

    /// A swipe on the visualizer: move `legs` stretches on (or back) through the
    /// scene's journey, or its day. Scenes without one ignore it.
    fn travel(&mut self, _legs: i32) {}

    /// The stretches of the scene's journey in the order it sails them, and
    /// the one it is in or bound for, for the chart a long press opens.
    /// Scenes without a journey have none.
    fn seas(&self) -> Option<(Vec<&'static str>, usize)> {
        None
    }

    /// Change the resolution the visual is drawn at; true if it changed.
    /// Scenes drawn at a fixed size ignore it.
    fn set_render_scale(&mut self, _gpu: &Graphics, _scale: f32) -> bool {
        false
    }

    /// Where the scene is, in a line for the frame-rate readout and for
    /// saving: enough to find the spot again. Scenes without a journey have
    /// none.
    fn whereabouts(&self) -> Option<String> {
        None
    }

    /// Text to lay over the scene, for scenes with a HUD.
    fn hud(&self) -> Option<Hud> {
        None
    }

    /// Labels on things in the scene, placed in the frame's pixels; moved
    /// every frame, so sent apart from the HUD.
    fn labels(&self) -> Vec<BodyLabel> {
        Vec::new()
    }

    /// What the ship's terminal a long press opens shows, for scenes with
    /// one (`solar::console`).
    fn console(&self) -> Option<Console> {
        None
    }

    /// An order from that terminal: the page it was given on and the code
    /// of the row chosen.
    fn order(&mut self, _page: i32, _code: i32) {}

    /// What the barometer and logbook a long press opens show, for scenes
    /// with them (the porthole). An order on page 0 sails into the weather
    /// of that row.
    fn barometer(&self) -> Option<&Barometer> {
        None
    }

    /// A diagnostic run (`crate::diagnostics`): make ready step `step` of a
    /// way through everything the scene shows, and say what it is and the
    /// clock to draw it from (None: carry on from where it is). None past
    /// the last step. Step 0 follows at least one frame drawn.
    fn diagnose(&mut self, _step: usize) -> Option<(String, Option<f64>)> {
        None
    }

    /// Whether the step is played with what a long press on the scene opens
    /// (the porthole's barometer) open over it.
    fn panel(&self) -> bool {
        false
    }

    /// The run over: back to what the scene was showing. It is configured
    /// again before its next frame.
    fn end_diagnosis(&mut self) {}

    /// Whether the scene is still making what it shows (maps, starfields):
    /// a diagnostic step waits for it before it measures.
    fn loading(&self) -> bool {
        false
    }
}

/// What the app steers the visualizer with, shared with its thread.
pub struct Controls {
    /// Turns the whole render thread off while the overlay is hidden.
    pub running: Arc<AtomicBool>,
    /// The scene the controller wants.
    pub scene: Arc<AtomicUsize>,
    /// Which scenes finished building, a bit each.
    pub available: Arc<AtomicU64>,
    /// Swipes on the visualizer, +1 on and -1 back; only the change since
    /// the last frame matters.
    pub travel: Arc<AtomicI64>,
    /// Orders from the ship's computer and the sea chart.
    pub orders: Arc<Mutex<Vec<(i32, i32)>>>,
    /// The porthole's settings, as its page has them.
    pub settings: Arc<Mutex<crate::porthole::settings::Settings>>,
    /// A benchmark asked for (`crate::diagnostics`).
    pub diagnose: Arc<Mutex<Option<crate::diagnostics::Request>>>,
}

/// Render the selected scene while the visualizer is visible.
pub fn spawn(ui: slint::Weak<AppWindow>, gpu: Graphics, controls: Controls) {
    let Controls {
        running,
        scene,
        available,
        travel,
        orders,
        settings,
        diagnose,
    } = controls;
    let spawned = std::thread::Builder::new()
        .name("visualizer".into())
        .spawn(move || {
            // Scenes are built on a thread of their own and handed over as each
            // is ready, so the first can show while the rest still compile their
            // shaders: on the Pi that takes a while.
            let (finished, built) = std::sync::mpsc::channel();
            let builder = gpu.clone();
            let wanted = scene.clone();
            let started = std::thread::Builder::new()
                .name("visualizer build".into())
                .spawn(move || {
                    // The scene wanted now first (the one the visualizer is
                    // waiting to show), then the rest in order.
                    let mut left: Vec<Scene> = Scene::ALL.to_vec();
                    while !left.is_empty() {
                        let want = wanted.load(Ordering::Relaxed);
                        let at = left.iter().position(|s| s.index() == want).unwrap_or(0);
                        let candidate = left.remove(at);
                        let begun = Instant::now();
                        let renderer = {
                            let _build = tracing::info_span!("build scene", scene = ?candidate).entered();
                            candidate.build(&builder)
                        };
                        let seconds = begun.elapsed().as_secs_f32();
                        match &renderer {
                            Ok(_) => tracing::info!(scene = ?candidate, seconds, "visualisation built"),
                            Err(err) => tracing::warn!(scene = ?candidate, %err, seconds, "this visualisation is unavailable"),
                        }
                        if finished.send((candidate, renderer.ok())).is_err() {
                            return;
                        }
                    }
                });
            if let Err(err) = started {
                tracing::warn!(%err, "cannot start building the visualisations");
                return;
            }
            let mut renderers: Vec<Option<Box<dyn Visual>>> =
                (0..Scene::ALL.len()).map(|_| None).collect();
            let mut mask = 0u64;
            // Scenes that could not be built: never waited for.
            let mut failed = 0u64;
            let mut building = true;
            // The scene the screen says is starting (`set_idle_starting`).
            let mut starting: Option<usize> = None;
            let mut slots = 0;
            // Take in whatever finished building since last time, and show the UI
            // its render targets. Returns false once the window has gone.
            let take_built = |renderers: &mut Vec<Option<Box<dyn Visual>>>,
                                  mask: &mut u64,
                                  failed: &mut u64,
                                  building: &mut bool,
                                  slots: &mut usize| {
                let mut fresh = false;
                loop {
                    match built.try_recv() {
                        Ok((candidate, renderer)) => {
                            if let Some(renderer) = renderer {
                                *mask |= 1 << candidate.index();
                                renderers[candidate.index()] = Some(renderer);
                                fresh = true;
                            } else {
                                *failed |= 1 << candidate.index();
                            }
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            if *building && *mask == 0 {
                                tracing::warn!("no idle visualisation could be created");
                            }
                            *building = false;
                            break;
                        }
                    }
                }
                if !fresh {
                    return true;
                }
                // Every scene owns a fixed block of slots in one flat image model,
                // so adding a scene needs no extra Slint property.
                let textures = renderers
                    .iter()
                    .flat_map(|renderer| match renderer {
                        Some(renderer) => (0..SLOTS)
                            .map(|frame| Some(renderer.texture(frame)))
                            .collect::<Vec<_>>(),
                        None => vec![None; SLOTS],
                    })
                    .collect::<Vec<_>>();
                *slots = textures.len();
                let shown = ui
                    .upgrade_in_event_loop(move |ui| ui.set_idle_frames(textures))
                    .is_ok();
                available.store(*mask, Ordering::SeqCst);
                shown
            };

            let budget = Duration::from_secs(1) / FPS as u32;
            let pacing = Pacing::from_env();
            let takes = Arc::new(Takes::default());
            let mut sent = 0u64;
            if pacing == Pacing::Display {
                tracing::info!("the visualizer is paced by the display");
            }
            let mut clocks = [0.0f64; Scene::ALL.len()];
            let mut sequences = [0usize; Scene::ALL.len()];
            let mut seed = world_seed();
            let mut last = Instant::now();
            let mut deadline = last;
            let mut active = usize::MAX;
            let mut travelled = travel.load(Ordering::Relaxed);
            // The chart the UI last had, sent again only when it changes.
            let mut charted: Option<(Vec<&'static str>, usize)> = None;
            let mut drawn = 0u32;
            // Time spent recording and submitting frames since the last
            // report. The GPU time comes from the V3D's busy counters on the
            // Pi, or from timer queries where the adapter has them.
            let mut busy = Duration::ZERO;
            let mut gpu_load = crate::gpu::GpuLoad::new();
            let mut reported = Instant::now();
            let mut in_flight = std::collections::VecDeque::new();
            // Whether the UI covers the scene, as of the frame it last took,
            // and whether it has since the last report.
            let covered = Arc::new(AtomicBool::new(false));
            let mut was_covered = false;
            // Adaptive resolution, off unless SPOTIFY_ROUND_ADAPTIVE is set:
            // the one-second report already has the GPU time, so step the
            // sea's render scale between 0.6 and 1.0 from it.
            let adaptive = std::env::var_os("SPOTIFY_ROUND_ADAPTIVE").is_some();
            let mut scale = 1.0f32;
            let mut shown_hud = Hud::default();
            let mut shown_labels: Vec<BodyLabel> = Vec::new();
            let mut shown_console: Option<Console> = None;
            let mut shown_barometer: Option<Barometer> = None;
            // The settings the active scene goes by.
            let mut configured: Option<crate::porthole::settings::Settings> = None;
            // Until when a diagnostic run's result holds the HUD.
            let mut notice: Option<Instant> = None;

            loop {
                if !take_built(&mut renderers, &mut mask, &mut failed, &mut building, &mut slots) {
                    return;
                }
                if mask == 0 && !building {
                    return;
                }
                // The scene wanted still being built: the screen says it is
                // starting (its picture, from the chooser), rather than show
                // black or another scene and cut to it when it is ready.
                let wanted = scene.load(Ordering::Relaxed).min(Scene::ALL.len() - 1);
                let waiting = (mask & (1 << wanted) == 0 && failed & (1 << wanted) == 0 && building)
                    || mask == 0;
                let now_starting = (waiting && running.load(Ordering::Relaxed)).then_some(wanted);
                if now_starting != starting {
                    starting = now_starting;
                    let shown = starting.map_or(-1, |s| s as i32);
                    if ui
                        .upgrade_in_event_loop(move |ui| ui.set_idle_starting(shown))
                        .is_err()
                    {
                        return;
                    }
                }
                if waiting {
                    std::thread::sleep(Duration::from_millis(50));
                    last = Instant::now();
                    deadline = last;
                    active = usize::MAX;
                    continue;
                }
                if !running.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(60));
                    last = Instant::now();
                    deadline = last;
                    active = usize::MAX;
                    continue;
                }
                // A diagnostic run, once every scene that will build has.
                let request = if building {
                    None
                } else {
                    diagnose.lock().unwrap_or_else(|e| e.into_inner()).take()
                };
                if let Some(request) = request {
                    if !run_diagnosis(&request, &ui, &gpu, &running, wanted, &mut renderers, &mut sequences) {
                        return;
                    }
                    shown_hud = Hud::default();
                    notice = Some(Instant::now() + Duration::from_secs(20));
                    active = usize::MAX;
                    last = Instant::now();
                    deadline = last;
                    continue;
                }
                // The run's result stays up a while before the scene's own
                // HUD comes back.
                if let Some(until) = notice
                    && Instant::now() > until
                {
                    notice = None;
                    let cleared = Hud::default();
                    if ui
                        .upgrade_in_event_loop(move |ui| ui.set_idle_hud(&cleared))
                        .is_err()
                    {
                        return;
                    }
                }

                let now = Instant::now();
                let dt = now.duration_since(last).as_secs_f64();
                last = now;

                let requested = scene.load(Ordering::Relaxed).min(Scene::ALL.len() - 1);
                let requested = if mask & (1 << requested) != 0 {
                    requested
                } else {
                    mask.trailing_zeros() as usize
                };
                let switched = requested != active;

                if switched {
                    shown_hud = Hud::default();
                    shown_labels.clear();
                    shown_console = None;
                    shown_barometer = None;
                    if ui
                        .upgrade_in_event_loop(|ui| ui.set_barometer(None))
                        .is_err()
                    {
                        return;
                    }
                    // Orders given to another visit are dropped.
                    orders.lock().unwrap_or_else(|e| e.into_inner()).clear();
                    if ui
                        .upgrade_in_event_loop(|ui| ui.set_console(None))
                        .is_err()
                    {
                        return;
                    }
                    let cleared = Hud::default();
                    let keep = notice.is_some();
                    if ui
                        .upgrade_in_event_loop(move |ui| {
                            if !keep {
                                ui.set_idle_hud(&cleared);
                            }
                            ui.set_idle_labels(&[]);
                        })
                        .is_err()
                    {
                        return;
                    }
                    // A new visit gets a fresh dive: different seabed, wreck,
                    // jellyfish and plankton.
                    active = requested;
                    configured = None;
                    seed = world_seed();
                    clocks[active] = 0.0;
                    // Swipes made before this visit belong to another one.
                    travelled = travel.load(Ordering::Relaxed);
                }
                clocks[active] += dt;

                let Some(renderer) = renderers[active].as_mut() else {
                    continue;
                };
                let swiped = travel.load(Ordering::Relaxed);
                if swiped != travelled {
                    // Half the circuit either way: any sea the chart names.
                    let most = crate::voyage::BIOMES as i64 / 2;
                    renderer.travel((swiped - travelled).clamp(-most, most) as i32);
                    travelled = swiped;
                }
                {
                    let wanted = settings.lock().unwrap_or_else(|e| e.into_inner());
                    if configured.as_ref() != Some(&*wanted) {
                        renderer.configure(&wanted);
                        configured = Some(wanted.clone());
                    }
                }
                let given: Vec<(i32, i32)> =
                    std::mem::take(&mut *orders.lock().unwrap_or_else(|e| e.into_inner()));
                for (page, code) in given {
                    renderer.order(page, code);
                }
                let seas = renderer.seas();
                if seas != charted {
                    charted = seas.clone();
                    let (names, here) = seas.unwrap_or_default();
                    if ui
                        .upgrade_in_event_loop(move |ui| ui.set_seas(&names, here))
                        .is_err()
                    {
                        return;
                    }
                }
                let current = sequences[active];
                let begun = Instant::now();
                let rendered = {
                    let _render =
                        tracing::trace_span!("render", scene = ?Scene::ALL[active]).entered();
                    renderer.render(&gpu, clocks[active], seed, current)
                };
                if let Err(err) = rendered {
                    tracing::warn!(%err, "drawing a visualisation failed");
                    std::thread::sleep(Duration::from_secs(1));
                    continue;
                }
                busy += begun.elapsed();
                if let Some(hud) = renderer.hud()
                    && notice.is_none()
                    && hud != shown_hud
                {
                    shown_hud = hud.clone();
                    if ui
                        .upgrade_in_event_loop(move |ui| ui.set_idle_hud(&hud))
                        .is_err()
                    {
                        return;
                    }
                }
                let console = renderer.console();
                if console != shown_console {
                    shown_console = console.clone();
                    if ui
                        .upgrade_in_event_loop(move |ui| ui.set_console(console.as_ref()))
                        .is_err()
                    {
                        return;
                    }
                }
                let barometer = renderer.barometer();
                if barometer != shown_barometer.as_ref() {
                    shown_barometer = barometer.cloned();
                    let barometer = shown_barometer.clone();
                    if ui
                        .upgrade_in_event_loop(move |ui| ui.set_barometer(barometer.as_ref()))
                        .is_err()
                    {
                        return;
                    }
                }
                let labels = renderer.labels();
                if labels != shown_labels {
                    shown_labels = labels.clone();
                    if ui
                        .upgrade_in_event_loop(move |ui| ui.set_idle_labels(&labels))
                        .is_err()
                    {
                        return;
                    }
                }
                // Shown right after the UI thread submits it: both run there,
                // in order. Only the sea image swaps.
                let slot = active * SLOTS + current;
                let counted = Arc::clone(&takes);
                let hidden = Arc::clone(&covered);
                if ui
                    .upgrade_in_event_loop(move |ui| {
                        ui.show_idle_frame(slot);
                        hidden.store(ui.scene_covered(), Ordering::Relaxed);
                        counted.record();
                    })
                    .is_err()
                {
                    return;
                }
                sent += 1;
                // Two frames in flight, no more: submitting faster than the GPU
                // finishes only queues work up ahead of the UI's frames, until
                // every frame on screen is late. One would leave the GPU idle
                // while the UI thread, waiting on the display, gets round to
                // submitting the next. Once a frame is done, the UI has taken it.
                in_flight.push_back(gpu.mark());
                while in_flight.len() > 1 {
                    if let Some(oldest) = in_flight.pop_front() {
                        // The result is only the wait; the display's GPU time
                        // comes from the counters or profiler below.
                        let _ = gpu.wait_for(&oldest, GPU_TIMEOUT);
                    }
                }
                sequences[active] = (current + 1) % SLOTS;
                drawn += 1;
                let hidden = covered.load(Ordering::Relaxed);
                was_covered |= hidden;
                if was_covered && reported.elapsed() >= Duration::from_secs(1) {
                    // A second with the scene held back says nothing of what
                    // it costs: neither shown nor adapted to.
                    let _ = gpu_load.per_frame(drawn);
                    let _ = takes.drain();
                    was_covered = hidden;
                    drawn = 0;
                    busy = Duration::ZERO;
                    reported = Instant::now();
                }
                if reported.elapsed() >= Duration::from_secs(1) {
                    let ms = busy.as_secs_f32() * 1e3 / drawn as f32;
                    // `-1` means this adapter exposes neither the V3D counters
                    // nor timer queries; the UI shows `—`, not a made-up 16.7.
                    let gpu_ms = gpu_load
                        .per_frame(drawn)
                        .or_else(|| gpu.gpu_ms())
                        .unwrap_or(-1.0);
                    if adaptive {
                        let target = 1000.0 / FPS as f32;
                        let next = if gpu_ms > target * 0.97 {
                            (scale - 0.05).max(0.6)
                        } else if gpu_ms < target * 0.80 {
                            (scale + 0.05).min(1.0)
                        } else {
                            scale
                        };
                        if (next - scale).abs() > 1e-3 {
                            scale = next;
                            let changed = renderers
                                .iter_mut()
                                .flatten()
                                .any(|r| r.set_render_scale(&gpu, scale));
                            // The UI holds images built from the old texture
                            // handles; hand it the rebuilt ones.
                            if changed {
                                let textures: Vec<Option<wgpu::Texture>> = renderers
                                    .iter()
                                    .flat_map(|r| match r {
                                        Some(r) => (0..SLOTS)
                                            .map(|f| Some(r.texture(f)))
                                            .collect::<Vec<_>>(),
                                        None => vec![None; SLOTS],
                                    })
                                    .collect();
                                if ui
                                    .upgrade_in_event_loop(move |ui| ui.set_idle_frames(textures))
                                    .is_err()
                                {
                                    return;
                                }
                            }
                        }
                    }
                    let (taken, short_gaps, long_gaps) = takes.drain();
                    tracing::debug!(
                        fps = drawn,
                        ms,
                        gpu_ms,
                        slots,
                        taken,
                        short_gaps,
                        long_gaps,
                        "visualizer"
                    );
                    let frames = drawn as i32;
                    let place = renderers[active]
                        .as_ref()
                        .and_then(|r| r.whereabouts())
                        .unwrap_or_default();
                    if ui
                        .upgrade_in_event_loop(move |ui| {
                            ui.set_scene_stats(frames, ms, gpu_ms, &place);
                        })
                        .is_err()
                    {
                        return;
                    }
                    drawn = 0;
                    busy = Duration::ZERO;
                    reported = Instant::now();
                }

                if hidden {
                    pace(begun + budget * COVERED);
                    deadline = Instant::now();
                    continue;
                }
                if pacing == Pacing::Display {
                    // The next frame starts once the UI has taken this one,
                    // so one is always waiting for the next refresh and
                    // never two (the first would never be shown).
                    takes.wait_for(sent, Duration::from_millis(100));
                    deadline = Instant::now();
                    continue;
                }
                deadline += budget;
                // A frame that ran long is not made up for by rushing the next
                // ones out back to back. But one late by less than a frame
                // keeps its place on the beat, and the next starts at once: on
                // GL the submit waits whenever the UI thread is presenting
                // (wgpu holds the context through `eglSwapBuffers`), and with
                // the beat restarted after each such wait the globe drew 60
                // frames in a little over a second, one refresh a second
                // showing a frame twice.
                let now = Instant::now();
                if deadline + budget < now {
                    deadline = now;
                }
                pace(deadline);
            }
        });

    if let Err(err) = spawned {
        tracing::warn!(%err, "cannot start the visualizer thread");
    }
}

/// A benchmark (`crate::diagnostics`, which says how each step is timed):
/// every scene built, each through its steps (`Visual::diagnose`) on the
/// benchmark's own seed. The report written where `request` says, also when
/// the run is cut short by the visualizer closing (`running`), and the UI
/// left on the scene it was on, `shown`. False once the window has gone.
fn run_diagnosis(
    request: &crate::diagnostics::Request,
    ui: &slint::Weak<AppWindow>,
    gpu: &Graphics,
    running: &AtomicBool,
    shown: usize,
    renderers: &mut [Option<Box<dyn Visual>>],
    sequences: &mut [usize],
) -> bool {
    use crate::diagnostics::{self as d, Baseline, Clocks, Machine, Report, Spread};
    if request.done.is_some() {
        std::thread::sleep(d::SETTLE);
    }
    let begun = Instant::now();
    let seed = d::SEED;
    let mut report = Report {
        format: d::FORMAT,
        started_unix: d::unix_now(),
        seed,
        frames_per_step: d::FRAMES,
        warm_frames: d::WARM_FRAMES,
        machine: Machine::now(&gpu.adapter, gpu.profiling()),
        before: Clocks::now(),
        ..Report::default()
    };
    tracing::info!(dir = %request.dir.display(), "benchmark started");
    // Tracy and the CPU sampler, for this run only (`profiling`).
    let profiling = crate::profiling::start();
    let _run = tracing::info_span!("benchmark").entered();
    let hud = |title: &str, lines: Vec<(String, String)>| {
        let hud = Hud {
            title: title.to_owned(),
            lines,
            ..Hud::default()
        };
        ui.upgrade_in_event_loop(move |ui| ui.set_idle_hud(&hud))
            .is_ok()
    };
    // The UI's own share of the GPU: a second with nothing drawn, the HUD
    // cleared so nothing on it animates.
    if !hud("", Vec::new()) {
        return false;
    }
    std::thread::sleep(Duration::from_millis(300));
    let busy = crate::gpu::engine_busy();
    std::thread::sleep(Duration::from_secs(1));
    if let (Some((bin0, render0)), Some((bin1, render1))) = (busy, crate::gpu::engine_busy()) {
        report.idle = Baseline {
            bin_ms_per_s: Some(bin1.saturating_sub(bin0) as f32 / 1e6),
            render_ms_per_s: Some(render1.saturating_sub(render0) as f32 / 1e6),
        };
    }
    let total = Scene::ALL.len();
    'scenes: for (index, scene) in Scene::ALL.iter().enumerate() {
        let Some(renderer) = renderers[index].as_mut() else {
            continue;
        };
        let name = format!("{scene:?}");
        let mut clock = 0.0f64;
        // The UI on the scene too: its frame's size, and its own overlays.
        let size = scene.size();
        if ui
            .upgrade_in_event_loop(move |ui| ui.set_idle_scene(index as i32, size))
            .is_err()
        {
            return false;
        }
        // Draw a frame, shown or not; its time on the thread.
        let mut draw =
            |renderer: &mut Box<dyn Visual>, clock: f64, show: bool| -> Option<Duration> {
                let current = sequences[index];
                let started = Instant::now();
                let rendered = {
                    let _frame = tracing::trace_span!("render", scene = %name, show).entered();
                    renderer.render(gpu, clock, seed, current)
                };
                if let Err(err) = rendered {
                    tracing::warn!(%err, "drawing a benchmark frame failed");
                }
                let took = started.elapsed();
                if show {
                    let slot = index * SLOTS + current;
                    ui.upgrade_in_event_loop(move |ui| ui.show_idle_frame(slot))
                        .ok()?;
                }
                sequences[index] = (current + 1) % SLOTS;
                Some(took)
            };
        // A frame on the benchmark's seed before the first step, so the
        // scene's visit is the benchmark's.
        if draw(renderer, clock, true).is_none() {
            return false;
        }
        let _ = gpu.wait(GPU_TIMEOUT);
        let mut k = 0;
        while let Some((label, at)) = renderer.diagnose(k) {
            if !running.load(Ordering::Relaxed) {
                report.aborted = true;
                renderer.end_diagnosis();
                break 'scenes;
            }
            if let Some(at) = at {
                clock = at;
            }
            // Leaving the visualizer stops the run within a frame.
            macro_rules! stop_if_left {
                () => {
                    if !running.load(Ordering::Relaxed) {
                        report.aborted = true;
                        renderer.end_diagnosis();
                        break 'scenes;
                    }
                };
            }
            tracing::info!(scene = %name, step = k, %label, "benchmark step");
            let _step = tracing::info_span!("step", scene = %name, step = k, %label).entered();
            if !hud(
                "BENCHMARK",
                vec![
                    ("Scene".into(), format!("{name} ({}/{total})", index + 1)),
                    ("Step".into(), format!("{}", k + 1)),
                    ("Showing".into(), label.clone()),
                ],
            ) {
                return false;
            }
            // Loaded and warm, shown as it goes.
            let loading = Instant::now();
            let mut load_frames = 0;
            let mut load_timed_out = false;
            loop {
                stop_if_left!();
                if draw(renderer, clock, true).is_none() {
                    return false;
                }
                let _ = gpu.wait(GPU_TIMEOUT);
                load_frames += 1;
                if load_frames >= d::WARM_FRAMES && !renderer.loading() {
                    break;
                }
                if loading.elapsed() > d::LOAD_LIMIT {
                    load_timed_out = true;
                    tracing::warn!(scene = %name, %label, "still loading; timed as it is");
                    break;
                }
            }
            let load_ms = loading.elapsed().as_secs_f32() * 1e3;
            let _timed = tracing::trace_span!("timed frames").entered();
            // Quiet: the HUD cleared and nothing shown, so the UI is not
            // redrawing while the step is timed.
            if !hud("", Vec::new()) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
            let machine = Clocks::now();
            let first = clock + 1.0 / FPS as f64;
            let before = crate::gpu::engine_busy();
            let mut cpu = Vec::with_capacity(d::FRAMES);
            let mut done = Vec::with_capacity(d::FRAMES);
            let mut whole = Vec::with_capacity(d::FRAMES);
            let mut timeouts = 0;
            // Timer-query times (only for passes drawn in `Graphics::profiled`,
            // and a frame or two behind): what this step's frames report,
            // the first two left out as perhaps the warm-up's.
            let _ = gpu.take_gpu_ms();
            let mut timer = Vec::new();
            for frame in 0..d::FRAMES {
                stop_if_left!();
                clock += 1.0 / FPS as f64;
                let started = Instant::now();
                let Some(took) = draw(renderer, clock, false) else {
                    return false;
                };
                let mark = gpu.mark();
                let finished = {
                    let _wait = tracing::trace_span!("gpu wait").entered();
                    gpu.wait_for(&mark, GPU_TIMEOUT)
                };
                crate::profiling::frame();
                if finished.is_none() {
                    timeouts += 1;
                    // Let it finish before the next, so frames never overlap.
                    let _ = gpu.wait(Duration::from_secs(5));
                }
                if let Some(ms) = gpu.take_gpu_ms()
                    && frame >= 2
                {
                    timer.push(ms);
                }
                cpu.push(took.as_secs_f32() * 1e3);
                done.push(finished.unwrap_or(GPU_TIMEOUT).as_secs_f32() * 1e3);
                whole.push(started.elapsed().as_secs_f32() * 1e3);
            }
            let engines = match (before, crate::gpu::engine_busy()) {
                (Some((bin0, render0)), Some((bin1, render1))) => (
                    Some(bin1.saturating_sub(bin0) as f32 / 1e6 / d::FRAMES as f32),
                    Some(render1.saturating_sub(render0) as f32 / 1e6 / d::FRAMES as f32),
                ),
                _ => (None, None),
            };
            // As the app plays it, where that could miss a refresh: the last
            // frame's moment over and over, shown, the UI drawing over it.
            let panel = renderer.panel();
            let mut live_fps = None;
            let mut live_gpu_ms = None;
            if panel || Spread::of(&whole).mean >= d::BUDGET_MS / 2.0 {
                let own = renderer.hud().unwrap_or_default();
                let barometer = if panel {
                    renderer.barometer().cloned()
                } else {
                    None
                };
                if ui
                    .upgrade_in_event_loop(move |ui| {
                        ui.set_idle_hud(&own);
                        ui.set_barometer(barometer.as_ref());
                        ui.set_charting(panel);
                    })
                    .is_err()
                {
                    return false;
                }
                let budget = Duration::from_secs(1) / FPS as u32;
                let mut deadline = Instant::now();
                let mut counted = (deadline, None);
                let mut in_flight = std::collections::VecDeque::new();
                for frame in 0..d::LIVE_WARM + d::LIVE_FRAMES {
                    if frame == d::LIVE_WARM {
                        counted = (Instant::now(), crate::gpu::engine_busy());
                    }
                    stop_if_left!();
                    if panel && !(frame as u32).is_multiple_of(COVERED) {
                        // The scene waits, as it does under the panel in the
                        // app; the panel is drawn, as when the dial turns.
                        if ui
                            .upgrade_in_event_loop(|ui| ui.window().request_redraw())
                            .is_err()
                        {
                            return false;
                        }
                    } else if draw(renderer, clock, true).is_none() {
                        return false;
                    }
                    in_flight.push_back(gpu.mark());
                    while in_flight.len() > 1 {
                        if let Some(oldest) = in_flight.pop_front() {
                            let _ = gpu.wait_for(&oldest, GPU_TIMEOUT);
                        }
                    }
                    deadline += budget;
                    let now = Instant::now();
                    if deadline + budget < now {
                        deadline = now;
                    }
                    pace(deadline);
                }
                live_fps = Some(d::LIVE_FRAMES as f32 / counted.0.elapsed().as_secs_f32());
                if let (Some((_, from)), Some((_, to))) = (counted.1, crate::gpu::engine_busy()) {
                    let ms = to.saturating_sub(from) as f32 / 1e6;
                    live_gpu_ms = Some(ms / d::LIVE_FRAMES as f32);
                }
                let _ = gpu.wait(GPU_TIMEOUT);
                if panel
                    && ui
                        .upgrade_in_event_loop(|ui| {
                            ui.set_charting(false);
                            ui.set_barometer(None);
                        })
                        .is_err()
                {
                    return false;
                }
            }
            report.steps.push(d::Step {
                scene: name.clone(),
                index: k,
                label,
                clock: first,
                load_ms,
                load_frames,
                load_timed_out,
                frames: d::FRAMES,
                cpu_ms: Spread::of(&cpu),
                gpu_done_ms: Spread::of(&done),
                frame_ms: Spread::of(&whole),
                gpu_timeouts: timeouts,
                gpu_bin_ms: engines.0,
                gpu_render_ms: engines.1,
                gpu_timer_ms: (!timer.is_empty()).then(|| Spread::of(&timer).p50),
                live_fps,
                live_gpu_ms,
                over_budget: whole.iter().filter(|&&t| t > d::BUDGET_MS).count(),
                over_double: whole.iter().filter(|&&t| t > 2.0 * d::BUDGET_MS).count(),
                place: renderer.whereabouts().unwrap_or_default(),
                machine,
                raw_cpu_ms: cpu,
                raw_gpu_done_ms: done,
                raw_frame_ms: whole,
            });
            // The step's last frame, for whoever is watching.
            if draw(renderer, clock, true).is_none() {
                return false;
            }
            k += 1;
        }
        renderer.end_diagnosis();
    }
    // The UI back on the scene it was on, whatever cut the run short.
    let size = Scene::ALL[shown].size();
    if ui
        .upgrade_in_event_loop(move |ui| {
            ui.set_charting(false);
            ui.set_barometer(None);
            ui.set_idle_scene(shown as i32, size);
        })
        .is_err()
    {
        return false;
    }
    report.after = Clocks::now();
    report.seconds = begun.elapsed().as_secs_f32();
    drop(_run);
    report.profile = profiling
        .finish(&request.dir.join(format!("bench-{}", report.started_unix)))
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    report.summarise();
    let written = report.write(&request.dir);
    if let Some(done) = &request.done {
        // Nobody watches: say how it went, and quit.
        if let Err(err) = &written {
            tracing::warn!(%err, "the benchmark report could not be written");
        }
        let _ = done.send(d::Outcome {
            report: written.ok(),
            aborted: report.aborted,
        });
        let _ = slint::quit_event_loop();
        return false;
    }
    let (title, line) = match written {
        Ok(path) => {
            tracing::info!(path = %path.display(), steps = report.steps.len(), aborted = report.aborted, "benchmark written");
            let title = if report.aborted {
                "BENCHMARK STOPPED"
            } else {
                "BENCHMARK DONE"
            };
            (title, path.display().to_string())
        }
        Err(err) => {
            tracing::warn!(%err, "the benchmark report could not be written");
            ("BENCHMARK FAILED", format!("{err:#}"))
        }
    };
    let mut lines = vec![("Report".to_owned(), line)];
    for s in &report.scenes {
        lines.push((
            s.scene.clone(),
            match s.live_fps_lowest {
                Some(fps) => format!(
                    "{:.1} ms mean · lowest {fps:.0} fps ({})",
                    s.frame_ms_mean, s.live_lowest_step
                ),
                None => format!(
                    "{:.1} ms mean · worst p95 {:.1} ms ({})",
                    s.frame_ms_mean, s.frame_ms_worst_p95, s.worst_step
                ),
            },
        ));
    }
    hud(title, lines)
}

/// How long to wait for the GPU, and the UI thread that submits for this one,
/// to finish a frame before drawing the next anyway, so a window that stops
/// drawing cannot stall the scene for good.
const GPU_TIMEOUT: Duration = Duration::from_millis(500);

/// A new world for each visit, or the one `SPOTIFY_ROUND_SEED` names, so live
/// measurements of two builds can sail the same sea.
fn world_seed() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    if let Some(seed) = std::env::var("SPOTIFY_ROUND_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        return seed;
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    nanos ^ rand::rng().next_u64()
}

/// Wait for `deadline`, spinning over the last fraction of a millisecond.
///
/// The Windows timer is coarse enough that a plain `sleep` to a 60 Hz deadline
/// lands a frame late about half the time; a short spin keeps motion even and
/// costs almost nothing.
fn pace(deadline: Instant) {
    const SPIN: Duration = Duration::from_micros(400);
    while let Some(rest) = deadline.checked_duration_since(Instant::now()) {
        if rest > SPIN {
            std::thread::sleep(rest - SPIN);
        } else {
            std::hint::spin_loop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every scene's benchmark plan, walked headless: each step made ready
    /// and a frame drawn at its moment, the scene where it said, the plan
    /// the same both times through, and the scene back to itself after.
    /// Each step's label and frame time to `bench-plan.txt` in
    /// `SOLAR_SHOTS_DIR`, with a frame of every tenth step.
    #[test]
    #[ignore = "builds every scene; needs a working GPU adapter"]
    fn benchmark_plans() {
        let dir = std::env::var("SOLAR_SHOTS_DIR").unwrap_or_else(|_| "target/solar-shots".into());
        std::fs::create_dir_all(&dir).expect("a directory");
        let only = std::env::var("BENCH_SCENES").ok();
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let seed = crate::diagnostics::SEED;
        let mut notes = String::new();
        for scene in Scene::ALL {
            if only.as_ref().is_some_and(|o| {
                !o.split(',')
                    .any(|s| s.eq_ignore_ascii_case(&format!("{scene:?}")))
            }) {
                continue;
            }
            let mut visual = scene.build(&gpu).expect("the scene");
            let mut labels = Vec::new();
            for pass in 0..2 {
                visual.render(&gpu, 0.0, seed, 0).expect("a frame");
                let mut clock = 0.0;
                let mut k = 0;
                while let Some((label, at)) = visual.diagnose(k) {
                    clock = at.unwrap_or(clock);
                    if pass == 0 {
                        // Every tenth step is loaded as the runner loads it
                        // (`Visual::loading`), and saved.
                        let loaded = if k % 10 == 0 {
                            let begun = Instant::now();
                            loop {
                                visual.render(&gpu, clock, seed, 0).expect("a frame");
                                let _ = gpu.wait(GPU_TIMEOUT);
                                if !visual.loading() {
                                    break format!(
                                        "loaded in {:.1} s",
                                        begun.elapsed().as_secs_f32()
                                    );
                                }
                                assert!(
                                    begun.elapsed() < crate::diagnostics::LOAD_LIMIT * 3,
                                    "{scene:?} step {k}: never done loading"
                                );
                            }
                        } else {
                            String::new()
                        };
                        let begun = Instant::now();
                        for _ in 0..3 {
                            visual.render(&gpu, clock, seed, 0).expect("a frame");
                            let _ = gpu.wait(GPU_TIMEOUT);
                        }
                        let ms = begun.elapsed().as_secs_f32() * 1e3 / 3.0;
                        let place = visual.whereabouts().unwrap_or_default();
                        // A lens scene's step names what it shows.
                        if matches!(
                            scene,
                            Scene::Observatory | Scene::Microscope | Scene::Porthole
                        ) {
                            assert!(
                                label.starts_with(&place),
                                "{scene:?} step {k}: {label} shows {place}"
                            );
                        }
                        notes.push_str(&format!(
                            "{scene:?} {k:03} {label} | {place} | {ms:.1} ms {loaded}\n"
                        ));
                        if k % 10 == 0 {
                            let pixels = read_back(&gpu, &visual.texture(0));
                            let size = visual.texture(0).width();
                            image::save_buffer(
                                std::path::Path::new(&dir)
                                    .join(format!("bench-{scene:?}-{k:03}.png")),
                                &pixels,
                                size,
                                size,
                                image::ExtendedColorType::Rgba8,
                            )
                            .expect("a frame");
                        }
                        labels.push(label);
                    } else {
                        assert_eq!(labels.get(k), Some(&label), "{scene:?} step {k} differs");
                    }
                    k += 1;
                }
                assert_eq!(k, labels.len(), "{scene:?}");
                assert!(k > 0, "{scene:?} has no steps");
                visual.end_diagnosis();
            }
            notes.push_str(&format!("{scene:?}: {} steps\n", labels.len()));
        }
        std::fs::write(std::path::Path::new(&dir).join("bench-plan.txt"), notes).expect("notes");
    }

    /// A texture's RGBA8 pixels.
    fn read_back(gpu: &Graphics, texture: &wgpu::Texture) -> Vec<u8> {
        let (w, h) = (texture.width(), texture.height());
        let row = (w * 4).div_ceil(256) * 256;
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bench read back"),
            size: u64::from(row * h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        gpu.queue.submit(Some(encoder.finish()));
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let data = slice.get_mapped_range().expect("mapped");
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let start = (y * row) as usize;
            out.extend_from_slice(&data[start..start + (w * 4) as usize]);
        }
        out
    }

    /// A minute of the display and the producer in virtual time, to see what
    /// each pacing does to the frames. The UI shows a new image at each refresh
    /// (every `refresh` seconds) if a frame has been posted since the last,
    /// taking every frame posted in the meantime: the last of them is shown,
    /// the others never are. Returns the refreshes that repeated a frame and
    /// the frames that were never shown.
    fn simulate(pacing: Pacing, refresh: f64, render: f64, jitter: f64) -> (u32, u32) {
        let (mut repeats, mut skipped) = (0, 0);
        let mut posted: Vec<f64> = Vec::new();
        let mut rng = 12345u64;
        let mut noise = move || {
            rng = rng
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (rng >> 33) as f64 / (1u64 << 31) as f64 * jitter
        };
        // When each frame is posted: by the timer at 1/60 s, or a render
        // after the UI took the last.
        let minute = 60.0;
        let refreshes = (minute / refresh) as usize;
        let mut next_post = 0.0f64;
        let mut taken_at = 0.0f64;
        let mut waiting = pacing == Pacing::Display;
        for k in 1..=refreshes {
            let v = k as f64 * refresh;
            match pacing {
                Pacing::Timer => {
                    while next_post + render <= v {
                        posted.push(next_post + render + noise());
                        next_post += 1.0 / FPS as f64;
                    }
                }
                Pacing::Display => {
                    if waiting && taken_at + render <= v {
                        posted.push(taken_at + render + noise());
                        waiting = false;
                    }
                }
            }
            let ready: Vec<f64> = posted.iter().copied().filter(|&t| t <= v).collect();
            posted.retain(|&t| t > v);
            if ready.is_empty() {
                repeats += 1;
            } else {
                skipped += ready.len() as u32 - 1;
                taken_at = v;
                waiting = pacing == Pacing::Display;
            }
        }
        (repeats, skipped)
    }

    #[test]
    fn the_display_sets_the_rate_where_a_timer_drifts() {
        // The Pi's panel: 85.5 MHz over 1280 x 1112 is 60.07 Hz.
        let refresh = 1.0 / 60.07;
        let (t_rep, t_skip) = simulate(Pacing::Timer, refresh, 0.009, 0.0015);
        let (d_rep, d_skip) = simulate(Pacing::Display, refresh, 0.009, 0.0015);
        println!(
            "timer: {t_rep} repeats, {t_skip} skipped; display: {d_rep} repeats, {d_skip} skipped"
        );
        assert!(t_rep + t_skip >= 3, "a timer drifts against the panel");
        assert!(d_rep + d_skip <= 1, "the display's own beat does not");
    }

    /// The round windows the screensaver picker shows, baked from a frame of
    /// each scene into `ui/images/scenes`: a crop of the frame, cut round,
    /// darkened toward its rim and lit by a soft reflection on the glass, set
    /// in a bezel of the scene's colour lit from the top left. Baked rather
    /// than drawn by Slint, whose renderers do not all clip a gradient to a
    /// rounded rectangle.
    #[test]
    #[ignore = "rewrites ui/images/scenes; needs a working GPU adapter"]
    fn picker_thumbnails() {
        use image::{RgbaImage, imageops};
        const SIDE: u32 = 220;
        // The glass's radius inside the bezel, in pixels.
        const GLASS: f32 = 104.0;
        let frame =
            |pixels: Vec<u8>, size: u32| RgbaImage::from_raw(size, size, pixels).expect("a frame");
        // Each scene: its name, its bezel's colour, a frame, the share of the
        // frame round its centre to show, and that centre.
        type Shot = (&'static str, [u8; 3], RgbaImage, f32, [f32; 2]);
        let shots: [Shot; 6] = [
            (
                "earth",
                [0x7c, 0xc4, 0xff],
                frame(crate::globe::render_once(0.0).unwrap(), crate::globe::SIZE),
                1.0,
                [0.5, 0.5],
            ),
            (
                "nautilus",
                [0xc9, 0xa3, 0x5a],
                frame(
                    crate::dive3d::render_once(70.0, 7_321).unwrap(),
                    crate::dive3d::SIZE,
                ),
                0.75,
                [0.5, 0.5],
            ),
            (
                "solar",
                [0xa9, 0x9c, 0xff],
                frame(
                    crate::solar::tests::render_once(11, "-high-orbit").0,
                    crate::solar::SIZE,
                ),
                0.8,
                [0.5, 0.5],
            ),
            (
                "observatory",
                [0xe2, 0xbd, 0x72],
                frame(
                    crate::observatory::Observatory::render_target("Saturn", 5),
                    crate::observatory::SIZE,
                ),
                0.42,
                [0.5, 0.5],
            ),
            (
                "microscope",
                [0x8f, 0xc9, 0x8a],
                frame(
                    crate::microscope::Microscope::render_slide("Diatoms, Rheinberg", 30.0, 40),
                    crate::microscope::SIZE,
                ),
                0.9,
                [0.5, 0.5],
            ),
            (
                "porthole",
                [0x7f, 0xb6, 0xd6],
                frame(
                    crate::porthole::Porthole::render_condition("Trade winds", 5),
                    crate::porthole::SIZE,
                ),
                0.9,
                [0.5, 0.5],
            ),
        ];
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/images/scenes");
        std::fs::create_dir_all(&dir).expect("the thumbnails' folder");
        for (name, rim, image, share, centre) in shots {
            let size = image.width() as f32;
            let crop = (size * share) as u32;
            let x = ((size * centre[0]) as u32).saturating_sub(crop / 2);
            let y = ((size * centre[1]) as u32).saturating_sub(crop / 2);
            let cut = imageops::crop_imm(&image, x, y, crop, crop).to_image();
            let glass_side = (GLASS * 2.0) as u32;
            let glass =
                imageops::resize(&cut, glass_side, glass_side, imageops::FilterType::Lanczos3);
            let inset = (SIDE - glass_side) / 2;
            let mut thumb = RgbaImage::new(SIDE, SIDE);
            imageops::overlay(&mut thumb, &glass, inset as i64, inset as i64);
            let half = SIDE as f32 * 0.5;
            for (px, py, pixel) in thumb.enumerate_pixels_mut() {
                let ox = px as f32 + 0.5 - half;
                let oy = py as f32 + 0.5 - half;
                let at = (ox * ox + oy * oy).sqrt();
                let dx = ox / GLASS;
                let dy = oy / GLASS;
                let r = at / GLASS;
                if r > 1.0 {
                    // The bezel: brighter where it faces the light at the
                    // top left, a dark groove where the glass sits, and its
                    // outer edge anti-aliased.
                    let facing = 0.5 - 0.5 * (ox + oy) / (at * std::f32::consts::SQRT_2);
                    let groove = (-(at - GLASS - 0.5).powi(2) / 1.2).exp();
                    let lip = (-(at - half + 1.8).powi(2) / 1.0).exp();
                    let shade = (0.45 + 0.9 * facing) * (1.0 - 0.85 * groove) + 0.25 * lip * facing;
                    for c in 0..3 {
                        let v = rim[c] as f32 / 255.0 * shade;
                        pixel[c] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                    }
                    pixel[3] = ((half - at + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
                    continue;
                }
                // Darker toward the rim, as through a thick lens.
                let shade = 1.0 - 0.45 * crate::lens::smooth(0.6, 1.0, r);
                // A soft reflection high on the left, and a faint one low on
                // the right, as on curved glass.
                let glint = |cx: f32, cy: f32, spread: f32, strength: f32| {
                    let (gx, gy) = ((dx - cx) / spread, (dy - cy) / (spread * 0.6));
                    strength * (-(gx * gx + gy * gy)).exp()
                };
                let shine = glint(-0.38, -0.5, 0.42, 0.16) + glint(0.45, 0.55, 0.3, 0.05);
                for c in 0..3 {
                    let v = pixel[c] as f32 / 255.0 * shade;
                    pixel[c] = ((v + shine * (1.0 - v)) * 255.0).round() as u8;
                }
                pixel[3] = 255;
            }
            thumb
                .save(dir.join(format!("{name}.png")))
                .expect("a thumbnail");
        }
    }

    #[test]
    fn an_empty_mask_offers_any_scene() {
        let picked: std::collections::HashSet<usize> =
            (0..400).map(|_| Scene::random(0).index()).collect();
        assert_eq!(picked.len(), Scene::ALL.len(), "{picked:?}");
    }

    #[test]
    fn only_available_scenes_are_chosen() {
        for _ in 0..64 {
            assert_eq!(Scene::random(0b10), Scene::Nautilus);
            assert_eq!(Scene::random(0b01), Scene::Globe);
            assert_eq!(Scene::random(0b100), Scene::Solar);
            assert_eq!(Scene::random(0b1000), Scene::Observatory);
            assert_eq!(Scene::random(0b10000), Scene::Microscope);
            assert_eq!(Scene::random(0b100000), Scene::Porthole);
        }
    }
}
