//! One wgpu device for the whole display.
//!
//! Slint renders the UI through wgpu (Skia on Vulkan, femtovg on OpenGL ES; see
//! [`backend_order`]), and the idle globe draws
//! into a texture on the same device, so a frame never leaves the GPU: no readback
//! and no re-upload. Slint has to be told about the device before any window
//! exists, which is why this sits in its own module rather than inside `globe`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use slint::wgpu_30::wgpu;
use wgpu_profiler::{GpuProfiler, GpuProfilerSettings};

/// A timer-query mark slot, and the pool it is returned to.
type MarkSlot = Arc<Mutex<Option<Duration>>>;
type MarkPool = Arc<Mutex<Vec<MarkSlot>>>;

/// The device and queue everything renders with.
#[derive(Clone)]
pub struct Graphics {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// No window and no event loop: submit on the calling thread.
    headless: bool,
    /// The Vulkan/adapter name, for the V3D checks and logs.
    #[allow(dead_code)]
    pub adapter: String,
    /// Timer-query profiling, when the adapter and `SPOTIFY_ROUND_PROFILE` ask
    /// for it. The V3D has no timestamp queries, so this is `None` on the Pi.
    profiler: Option<Arc<Mutex<GpuProfiler>>>,
    /// Set by [`Graphics::profiled`] so [`Graphics::submit`] knows to close the
    /// profiler frame after the command buffer has actually been submitted.
    profile_pending: Arc<AtomicBool>,
    /// The `Mark` slots, reused instead of allocating an `Arc` per frame.
    marks: MarkPool,
    /// The last actual GPU time from the timer-query profiler, if it is
    /// running. On the V3D the profiler is absent; `GpuLoad` reads its busy
    /// counters instead.
    last_gpu_ms: Arc<Mutex<Option<f32>>>,
    /// The driver's compiled pipelines, kept on disk between runs where the
    /// backend can (Vulkan), so a start-up need not compile every variant
    /// again; and the file it is kept in.
    pipeline_cache: Option<(wgpu::PipelineCache, PathBuf)>,
}

/// A point in the queue, made by [`Graphics::mark`]: set to the time the GPU
/// took once everything submitted before it is done.
pub struct Mark {
    slot: MarkSlot,
    pool: MarkPool,
}

impl Drop for Mark {
    /// Back to the pool only once the GPU has reached it: a mark given up
    /// on (`wait_for` timed out) still has its callback to come, which would
    /// fill in the slot for whichever later mark had it. Such a slot is let
    /// go, and freed when the callback runs.
    fn drop(&mut self) {
        let reached = self
            .slot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some();
        if !reached {
            return;
        }
        self.pool
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(self.slot.clone());
    }
}

impl Graphics {
    /// Submit work recorded on a thread other than the UI thread.
    ///
    /// The submission itself is made on the UI thread. Before wgpu reconfigures
    /// the window's surface it waits for the queue to drain, and fails if
    /// another thread submits meanwhile; Slint reconfigures on the UI thread
    /// whenever the swapchain goes out of date, on Wayland even on the first
    /// frame, so a scene submitting from its own thread could bring the whole
    /// display down. The UI thread runs these in order, after anything this
    /// thread handed it before.
    ///
    /// Buffer and texture writes made before this call are in the submission;
    /// writes made after it may be too, until [`Graphics::wait`] says it is done.
    pub fn submit(&self, commands: wgpu::CommandBuffer) {
        let queue = self.queue.clone();
        let profiler = self.profiler.clone();
        let pending = self.profile_pending.clone();
        let last_gpu_ms = self.last_gpu_ms.clone();
        self.on_ui_thread(move || {
            queue.submit(std::iter::once(commands));
            if let Some(profiler) = profiler
                && pending.swap(false, Ordering::AcqRel)
            {
                let mut guard = profiler
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if let Err(err) = guard.end_frame() {
                    tracing::warn!(%err, "cannot close the GPU profile frame");
                } else if let Some(frame) =
                    guard.process_finished_frame(queue.get_timestamp_period())
                {
                    if let Some(ms) = profile_ms(&frame) {
                        *last_gpu_ms
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(ms);
                    }
                    log_profile(&frame);
                }
            }
        });
    }

    /// Write `data` into `texture` on the UI thread, in order with what
    /// [`Graphics::submit`] hands it: after the work submitted before, and
    /// before the work submitted after.
    ///
    /// For any texture that submitted work may use. `Queue::write_texture`
    /// locks the texture's state and then the device's; a submission that uses
    /// the texture locks them the other way round. From two threads at once
    /// each can wait for the other for good, and the UI freezes with them
    /// (wgpu-core 30.0.1). A texture nothing submitted has used yet can be
    /// written from any thread.
    pub fn write_texture(
        &self,
        texture: &wgpu::Texture,
        mip_level: u32,
        origin: wgpu::Origin3d,
        data: Vec<u8>,
        layout: wgpu::TexelCopyBufferLayout,
        size: wgpu::Extent3d,
    ) {
        let queue = self.queue.clone();
        let texture = texture.clone();
        self.on_ui_thread(move || {
            let at = wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level,
                origin,
                aspect: wgpu::TextureAspect::All,
            };
            queue.write_texture(at, &data, layout, size);
        });
    }

    /// Call `done` with the time from submission once the GPU has finished
    /// everything submitted so far, including what [`Graphics::submit`] has
    /// handed the UI thread. Called from a later poll of the device.
    pub fn when_done(&self, done: impl FnOnce(Duration) + Send + 'static) {
        let queue = self.queue.clone();
        self.on_ui_thread(move || {
            let submitted = Instant::now();
            queue.on_submitted_work_done(move || done(submitted.elapsed()));
        });
    }

    /// A marker after everything submitted so far, to wait for later with
    /// [`Graphics::wait_for`].
    pub fn mark(&self) -> Mark {
        let slot = self
            .marks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pop()
            .unwrap_or_else(|| Arc::new(std::sync::Mutex::new(None)));
        *slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        let report = slot.clone();
        self.when_done(move |took| {
            *report
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(took)
        });
        Mark {
            slot,
            pool: self.marks.clone(),
        }
    }

    /// Wait until the GPU has finished everything submitted so far.
    pub fn wait(&self, timeout: Duration) -> Option<Duration> {
        self.wait_for(&self.mark(), timeout)
    }

    /// Wait until the GPU has finished everything submitted before `mark`,
    /// polling the device rather than blocking on it so the UI thread's own
    /// submissions are never held up. Returns how long that took from its
    /// submission, or `None` after `timeout`.
    pub fn wait_for(&self, mark: &Mark, timeout: Duration) -> Option<Duration> {
        let until = Instant::now() + timeout;
        loop {
            let took = *mark
                .slot
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if took.is_some() || Instant::now() >= until {
                return took;
            }
            let _ = self.device.poll(wgpu::PollType::Poll);
            std::thread::sleep(Duration::from_micros(250));
        }
    }

    /// The last profiled submission's GPU time in milliseconds (its
    /// [`Graphics::profiled`] scopes together), when timer queries are
    /// available. The V3D has none; [`GpuLoad`] reads its engine counters.
    pub fn gpu_ms(&self) -> Option<f32> {
        self.profiler.as_ref()?;
        *self
            .last_gpu_ms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// [`Graphics::gpu_ms`], taken: `None` until a profiled pass reports
    /// again. For a benchmark, so a step never reads an earlier one's.
    pub fn take_gpu_ms(&self) -> Option<f32> {
        self.profiler.as_ref()?;
        self.last_gpu_ms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }

    /// The pipeline cache to create pipelines with, where there is one.
    pub fn pipeline_cache(&self) -> Option<&wgpu::PipelineCache> {
        self.pipeline_cache.as_ref().map(|(cache, _)| cache)
    }

    /// Write the pipeline cache to disk, with every pipeline compiled so far.
    /// Called once a scene has made its pipelines; costs nothing without a
    /// cache. Written beside the file and renamed over it, so a crash never
    /// leaves half a cache.
    pub fn save_pipeline_cache(&self) {
        let Some((cache, path)) = &self.pipeline_cache else {
            return;
        };
        let Some(data) = cache.get_data() else {
            return;
        };
        let temporary = path.with_extension("tmp");
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&temporary, &data))
            .and_then(|()| std::fs::rename(&temporary, path));
        match written {
            Ok(()) => {
                tracing::debug!(path = %path.display(), bytes = data.len(), "pipeline cache saved")
            }
            Err(err) => {
                tracing::warn!(%err, path = %path.display(), "cannot save the pipeline cache")
            }
        }
    }

    /// Whether timer-query profiling is active.
    pub fn profiling(&self) -> bool {
        self.profiler.is_some()
    }

    /// Run `f` inside a wgpu-profiler scope, if timer queries are available.
    ///
    /// The scope is closed and its queries resolved before this returns; the
    /// frame is ended after the command buffer is submitted. Without timer
    /// queries (the V3D, for example) this is just `f(encoder)`.
    pub fn profiled<R>(
        &self,
        label: &str,
        encoder: &mut wgpu::CommandEncoder,
        f: impl FnOnce(&mut wgpu::CommandEncoder) -> R,
    ) -> R {
        let scope = self.begin_profiled(label, encoder);
        let result = f(encoder);
        self.end_profiled(scope, encoder);
        result
    }

    /// Open a profiler scope over what is recorded into `encoder` until
    /// [`Graphics::end_profiled`], for work too long or too tangled to put
    /// in a closure for [`Graphics::profiled`]. Every scope opened must be
    /// ended, and the encoder submitted.
    pub fn begin_profiled(&self, label: &str, encoder: &mut wgpu::CommandEncoder) -> Profiled {
        Profiled(self.profiler.as_ref().map(|profiler| {
            profiler
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .begin_query(label, encoder)
        }))
    }

    /// Close `scope` and resolve its queries into `encoder`.
    pub fn end_profiled(&self, scope: Profiled, encoder: &mut wgpu::CommandEncoder) {
        let (Some(profiler), Some(query)) = (&self.profiler, scope.0) else {
            return;
        };
        let mut guard = profiler
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.end_query(encoder, query);
        guard.resolve_queries(encoder);
        self.profile_pending.store(true, Ordering::Release);
    }

    fn on_ui_thread(&self, work: impl FnOnce() + Send + 'static) {
        if self.headless {
            work();
        } else if let Err(err) = slint::invoke_from_event_loop(work) {
            tracing::warn!(%err, "the UI thread is gone; GPU work dropped");
        }
    }
}

/// The backends to try, in order. `WGPU_BACKEND` picks one instead (`gl`,
/// `vulkan`, …), to compare the Pi's two drivers.
///
/// On the Pi (Linux on arm64) OpenGL ES comes first headless: Mesa's GL driver
/// runs the V3D 7.1's early-Z, and its Vulkan driver (v3dv, as of Mesa 26.2)
/// never does, which made every frame of the dive 0.9-2.6 ms slower. The
/// display follows [`display_on_gl`]: on GL the window is drawn by femtovg
/// (Skia draws only on Vulkan, Metal or DX12 wgpu devices), on Vulkan by Skia.
/// Any other backend is only a convenience for a machine without either.
fn backend_order(headless: bool) -> Vec<wgpu::Backends> {
    if let Some(chosen) = wgpu::Backends::from_env() {
        return vec![chosen];
    }
    let pi = cfg!(all(target_os = "linux", target_arch = "aarch64"));
    if pi && (headless || display_on_gl()) {
        vec![
            wgpu::Backends::GL,
            wgpu::Backends::VULKAN,
            wgpu::Backends::all(),
        ]
    } else {
        vec![wgpu::Backends::VULKAN, wgpu::Backends::all()]
    }
}

/// Whether the display opens its device on OpenGL ES first:
/// `SPOTIFY_ROUND_DISPLAY=gl` or `=vulkan`, and [`DISPLAY_GL_DEFAULT`]
/// otherwise. GL presents under cage only because the device is made on the
/// event loop's own `wl_display` (`install`), and its UI is femtovg's.
fn display_on_gl() -> bool {
    match std::env::var("SPOTIFY_ROUND_DISPLAY") {
        Ok(v) if v.eq_ignore_ascii_case("gl") => true,
        Ok(v) if v.eq_ignore_ascii_case("vulkan") => false,
        _ => DISPLAY_GL_DEFAULT,
    }
}

/// The display's backend when `SPOTIFY_ROUND_DISPLAY` is unset: Vulkan + Skia.
/// GL measured as fast or faster in the benchmarks (`docs/handoff/d1.md`,
/// `d2.md`, in git at `da1fb0d`), but on the kiosk in daily use Vulkan was
/// faster, and GL's driver costs more CPU on the UI thread
/// (`globe-etc2-gl-cpu.md`, the same); `gl` still switches to it.
const DISPLAY_GL_DEFAULT: bool = false;

/// Create the device and make Slint use it, on the first backend of
/// [`backend_order`] that opens.
///
/// Under winit the instance is made on the event loop's own display connection
/// (`request_graphics_api_for_display`, a patch to Slint's winit backend in
/// `vendor/`): wgpu 30's GL backend presents to a Wayland window only from an
/// instance created on that window's `wl_display`. Without it a GL device draws
/// every frame and none reaches the screen.
pub fn install() -> Result<Graphics> {
    #[cfg(not(feature = "kms"))]
    {
        let opened = std::rc::Rc::new(std::cell::RefCell::new(None));
        let found = opened.clone();
        let backend = i_slint_backend_winit::Backend::builder()
            .request_graphics_api_for_display(move |display| {
                let (graphics, configuration) = open_display(Some(display))
                    .map_or_else(|err| (Err(err), None), |(g, c)| (Ok(g), Some(c)));
                *found.borrow_mut() = Some(graphics);
                // Slint falls back to its own choice if this one failed; the
                // error is reported from `install` below.
                configuration.map_or(
                    i_slint_core::graphics::RequestedGraphicsAPI::Vulkan,
                    i_slint_core::graphics::RequestedGraphicsAPI::WGPU30,
                )
            })
            .build()?;
        slint::platform::set_platform(Box::new(backend))
            .map_err(|err| anyhow::anyhow!("cannot install the winit backend: {err}"))?;
        let graphics = opened
            .borrow_mut()
            .take()
            .unwrap_or_else(|| Err(anyhow::anyhow!("the winit backend opened no display")))?;
        Ok(graphics)
    }
    #[cfg(feature = "kms")]
    {
        let (graphics, configuration) = open_display(None)?;
        // Without a compositor the DRM/KMS backend draws straight to the panel.
        slint::BackendSelector::new()
            .require_wgpu_30(configuration)
            .backend_name("linuxkms".into())
            .select()?;
        Ok(graphics)
    }
}

/// Open the display's device on the first backend of [`backend_order`] that
/// works, on `display` when there is one, and the configuration that hands it
/// to Slint.
fn open_display<D: wgpu::wgt::WgpuHasDisplayHandle + Clone>(
    display: Option<D>,
) -> Result<(Graphics, slint::wgpu_30::WGPUConfiguration)> {
    let mut last = "no GPU adapter available".to_owned();
    for backends in backend_order(false) {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            display: display
                .clone()
                .map(|d| Box::new(d) as Box<dyn wgpu::wgt::WgpuHasDisplayHandle>),
            ..wgpu::InstanceDescriptor::new_without_display_handle_from_env()
        });
        let Ok(adapter) =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                ..Default::default()
            }))
        else {
            last = format!("no adapter for {backends:?}");
            continue;
        };
        let info = adapter.get_info();
        let on_display = display.is_some();
        let graphics = match open(&adapter, "display", false) {
            Ok(graphics) => graphics,
            Err(err) => {
                last = format!("cannot open the {} adapter: {err}", info.name);
                continue;
            }
        };
        tracing::info!(
            adapter = %info.name,
            backend = ?info.backend,
            driver = %info.driver_info,
            on_display,
            profiling = graphics.profiling(),
            "graphics"
        );
        if v3dv_without_early_z(&info) {
            tracing::warn!(
                driver = %info.driver_info,
                "this v3dv never turns on the Pi 5's early-Z, ~0.8 ms a frame; \
                 Raspberry Pi OS has the fix in Mesa 26.2.8: sudo apt full-upgrade"
            );
        }
        let configuration = slint::wgpu_30::WGPUConfiguration::Manual {
            instance,
            adapter,
            device: graphics.device.clone(),
            queue: graphics.queue.clone(),
        };
        return Ok((graphics, configuration));
    }
    anyhow::bail!(last)
}

/// Whether `info` is Mesa's Vulkan driver for the Pi 5 in a release whose
/// early-Z is never enabled on V3D 7.1 (`docs/perf/perf-bottlenecks.md`
/// §3.1; fixed by Mesa commit 197b513e, in 26.2.7 and 26.3.0).
fn v3dv_without_early_z(info: &wgpu::AdapterInfo) -> bool {
    info.backend == wgpu::Backend::Vulkan
        && info.name.contains("V3D 7")
        && mesa_version(&info.driver_info).is_some_and(|v| v < (26, 2, 7))
}

/// The version in a Mesa driver string such as "Mesa 26.2.2-1~bpo13+0~rpt1".
fn mesa_version(driver_info: &str) -> Option<(u32, u32, u32)> {
    let rest = driver_info.split("Mesa ").nth(1)?;
    let digits: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let mut parts = digits.split('.').map(|p| p.parse::<u32>().ok());
    Some((
        parts.next()??,
        parts.next()??,
        parts.next().flatten().unwrap_or(0),
    ))
}

/// A device for headless rendering, without touching Slint's backend. Only the
/// design previews use this.
#[cfg(test)]
pub fn headless() -> Result<Graphics> {
    let mut last = anyhow::anyhow!("no GPU adapter available");
    for backends in backend_order(true) {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            ..wgpu::InstanceDescriptor::new_without_display_handle_from_env()
        });
        match pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        })) {
            Ok(adapter) => return open(&adapter, "preview", true),
            Err(err) => last = err.into(),
        }
    }
    Err(last)
}

/// Open a device, optionally with wgpu-profiler's timer-query features.
fn open(adapter: &wgpu::Adapter, label: &str, headless: bool) -> Result<Graphics> {
    let profile = std::env::var_os("SPOTIFY_ROUND_PROFILE").is_some();
    let mut features = wgpu::Features::empty();
    if profile {
        let wanted =
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        if adapter.features().contains(wanted) {
            features = adapter.features() & GpuProfiler::ALL_WGPU_TIMER_FEATURES;
        } else {
            tracing::info!(
                adapter = %adapter.get_info().name,
                "wgpu-profiler needs timestamp queries; disabled"
            );
        }
    }
    // The globe's maps are ETC2 and EAC where the GPU samples them (the V3D
    // does, on GL and Vulkan alike); without it, or with `SPOTIFY_ROUND_ETC2=0`
    // to compare, they are uploaded uncompressed.
    if std::env::var("SPOTIFY_ROUND_ETC2").as_deref() != Ok("0") {
        features |= adapter.features() & wgpu::Features::TEXTURE_COMPRESSION_ETC2;
    }
    // Headless, count each draw's fragments if the driver can: the Pi
    // estimate (`pi_estimate`) multiplies them by the Pi's own shader costs.
    if headless
        && adapter
            .features()
            .contains(wgpu::Features::PIPELINE_STATISTICS_QUERY)
    {
        features |= wgpu::Features::PIPELINE_STATISTICS_QUERY;
    }
    // A cache of compiled pipelines on disk, for the display (the
    // benchmarks and screenshots compile from scratch each run).
    let cache_file = (!headless)
        .then(|| pipeline_cache_file(adapter))
        .flatten()
        .filter(|_| adapter.features().contains(wgpu::Features::PIPELINE_CACHE));
    if cache_file.is_some() {
        features |= wgpu::Features::PIPELINE_CACHE;
    }
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some(label),
        required_features: features,
        required_limits: required_limits(&adapter.limits()),
        ..Default::default()
    }))?;
    let pipeline_cache = cache_file.map(|path| {
        let data = std::fs::read(&path).ok();
        // SAFETY: the data, if any, is what `PipelineCache::get_data` gave a
        // previous run, in a file named by `pipeline_cache_key` for this
        // adapter and driver; wgpu checks its header against the adapter and
        // `fallback` starts the cache empty if it does not match.
        let cache = unsafe {
            device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
                label: Some("Pipeline cache"),
                data: data.as_deref(),
                fallback: true,
            })
        };
        (cache, path)
    });
    let profiler = if features.contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS) {
        let settings = GpuProfilerSettings {
            enable_debug_groups: false,
            ..Default::default()
        };
        match GpuProfiler::new(&device, settings) {
            Ok(profiler) => {
                tracing::info!(adapter = %adapter.get_info().name, "wgpu-profiler enabled");
                Some(Arc::new(Mutex::new(profiler)))
            }
            Err(err) => {
                tracing::warn!(%err, "cannot create the GPU profiler");
                None
            }
        }
    } else {
        None
    };
    Ok(Graphics {
        device,
        queue,
        headless,
        adapter: adapter.get_info().name,
        profiler,
        profile_pending: Arc::new(AtomicBool::new(false)),
        marks: Arc::new(Mutex::new(Vec::new())),
        last_gpu_ms: Arc::new(Mutex::new(None)),
        pipeline_cache,
    })
}

/// The limits the device is opened with: what the scenes need, no more, so
/// a desktop GPU enforces what the Pi's V3D allows (sixteen sampled textures a
/// stage, four colour targets, 16 KiB uniform blocks, fifteen varyings)
/// instead of letting a scene grow past it unnoticed. That is wgpu's
/// downlevel baseline with 8192-texel 2D textures (the largest planet maps
/// and the Earth's), each limit lowered to the adapter's where it has less.
fn required_limits(adapter: &wgpu::Limits) -> wgpu::Limits {
    wgpu::Limits {
        max_texture_dimension_1d: 8192,
        max_texture_dimension_2d: 8192,
        ..wgpu::Limits::downlevel_defaults()
    }
    .or_worse_values_from(adapter)
}

/// Where the pipeline cache for `adapter` is kept, if its backend has one
/// and `SPOTIFY_ROUND_PIPELINE_CACHE` is not `0`: the user's cache
/// directory, a file per adapter and driver.
fn pipeline_cache_file(adapter: &wgpu::Adapter) -> Option<PathBuf> {
    if std::env::var("SPOTIFY_ROUND_PIPELINE_CACHE").as_deref() == Ok("0") {
        return None;
    }
    let key = wgpu::util::pipeline_cache_key(&adapter.get_info())?;
    let dirs = directories::ProjectDirs::from("", "", "spotify-round")?;
    Some(dirs.cache_dir().join("pipelines").join(key))
}

/// The GPU time of one finished profiler frame, in milliseconds: its
/// top-level scopes together (the Nautilus' one; the globe's frame; a lens
/// scene's layer and frame; the solar tour's streaming, stars and frame; or
/// a bake).
/// A profiler scope [`Graphics::begin_profiled`] opened: nothing without
/// timer queries.
#[must_use = "end it with Graphics::end_profiled"]
pub struct Profiled(Option<wgpu_profiler::GpuProfilerQuery>);

fn profile_ms(frame: &[wgpu_profiler::GpuTimerQueryResult]) -> Option<f32> {
    frame
        .iter()
        .filter_map(|query| query.time.as_ref())
        .map(|time| ((time.end - time.start) * 1e3) as f32)
        .reduce(|a, b| a + b)
}

/// The Raspberry Pi's V3D busy counters, read from
/// `/sys/class/drm/card*/device/gpu_stats`. Each engine line is
/// `name timestamp jobs runtime`: `runtime` is cumulative busy nanoseconds.
/// The render engine's delta over the display's reporting second, divided by
/// the frames drawn, is the GPU time per frame on the device. Other GPUs have
/// no such file; there [`Graphics::gpu_ms`] takes over or the display says
/// `—`.
pub struct GpuLoad {
    path: Option<PathBuf>,
    last: Option<u64>,
}

impl GpuLoad {
    pub fn new() -> Self {
        let path = gpu_stats_path();
        let last = path.as_deref().and_then(read_render_runtime);
        Self { path, last }
    }

    /// GPU milliseconds per frame over `frames` frames since the last call.
    /// The first call only takes the baseline.
    pub fn per_frame(&mut self, frames: u32) -> Option<f32> {
        let now = read_render_runtime(self.path.as_deref()?)?;
        let last = self.last.replace(now)?;
        let delta = now.checked_sub(last)?;
        // A counter reset or a long stall is not a frame cost.
        if frames == 0 || delta > 5_000_000_000 {
            return None;
        }
        Some(delta as f32 / 1e6 / frames as f32)
    }
}

fn gpu_stats_path() -> Option<PathBuf> {
    let entries = std::fs::read_dir("/sys/class/drm").ok()?;
    entries.flatten().find_map(|entry| {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with("card") {
            return None;
        }
        let path = entry.path().join("device/gpu_stats");
        path.is_file().then_some(path)
    })
}

fn read_render_runtime(path: &std::path::Path) -> Option<u64> {
    let text = std::fs::read_to_string(path).ok()?;
    render_runtime(&text)
}

fn render_runtime(text: &str) -> Option<u64> {
    engine_runtime(text, "render")
}

/// The busy nanoseconds so far of the V3D's binning engine, which runs the
/// vertex shaders' binning pass and sorts triangles into tiles, and of its
/// render engine, which runs the vertex shaders again and every fragment:
/// how much of a frame is geometry and how much is pixels. `None` where there
/// is no `gpu_stats`.
#[cfg_attr(not(test), allow(dead_code))]
pub fn engine_busy() -> Option<(u64, u64)> {
    let text = std::fs::read_to_string(gpu_stats_path()?).ok()?;
    Some((
        engine_runtime(&text, "bin")?,
        engine_runtime(&text, "render")?,
    ))
}

fn engine_runtime(text: &str, engine: &str) -> Option<u64> {
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        if fields.next() != Some(engine) {
            continue;
        }
        fields.next()?; // timestamp
        fields.next()?; // jobs
        return fields.next()?.parse().ok();
    }
    None
}

/// Log the slowest scopes of one finished profiler frame.
fn log_profile(frame: &[wgpu_profiler::GpuTimerQueryResult]) {
    for query in frame {
        let Some(time) = &query.time else {
            continue;
        };
        tracing::info!(
            scope = %query.label,
            ms = (time.end - time.start) * 1e3,
            "gpu profile"
        );
        log_profile(&query.nested_queries);
    }
}

/// Read a square RGBA texture back to CPU pixels, for tests and reference
/// frames.
#[cfg(test)]
pub(crate) fn read_texture(gpu: &Graphics, texture: &wgpu::Texture, size: u32) -> Vec<u8> {
    let padded_row = (size * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
        * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Readback"),
        size: u64::from(padded_row) * u64::from(size),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Readback"),
        });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_row),
                rows_per_image: Some(size),
            },
        },
        wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit(std::iter::once(encoder.finish()));
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |r| r.expect("a mapped frame"));
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    {
        let data = slice.get_mapped_range().expect("a mapped frame");
        for row in 0..size as usize {
            let start = row * padded_row as usize;
            pixels.extend_from_slice(&data[start..start + (size * 4) as usize]);
        }
    }
    buffer.unmap();
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesa_versions_are_read_from_the_driver_string() {
        assert_eq!(mesa_version("Mesa 26.2.2-1~bpo13+0~rpt1"), Some((26, 2, 2)));
        assert_eq!(mesa_version("Mesa 26.3.0"), Some((26, 3, 0)));
        assert_eq!(mesa_version("Mesa 27.0-devel (git-1234)"), Some((27, 0, 0)));
        assert_eq!(mesa_version("NVIDIA 550.1"), None);
        let pi = |driver: &str| wgpu::AdapterInfo {
            name: "V3D 7.1.7.0".into(),
            driver_info: driver.into(),
            backend: wgpu::Backend::Vulkan,
            ..wgpu::AdapterInfo::new(wgpu::DeviceType::IntegratedGpu, wgpu::Backend::Vulkan)
        };
        assert!(v3dv_without_early_z(&pi("Mesa 26.2.2-1~bpo13+0~rpt1")));
        assert!(!v3dv_without_early_z(&pi("Mesa 26.2.8")));
        assert!(!v3dv_without_early_z(&pi("Mesa 26.3.0")));
    }

    #[test]
    fn the_v3d_counter_parser_reads_the_render_engine() {
        let text = "queue\ttimestamp\tjobs\truntime\n\
                    bin\t96819875704297\t25518675\t7578612819218\n\
                    render\t96819875704297\t25518675\t50863620570058\n\
                    tfu\t96819875704297\t31475491\t8148262068943\n";
        assert_eq!(render_runtime(text), Some(50_863_620_570_058));
        assert_eq!(engine_runtime(text, "bin"), Some(7_578_612_819_218));
        assert_eq!(render_runtime("no counters here\n"), None);
    }

    #[test]
    fn the_profiler_finds_the_nautilus_scope() {
        let time = 0.001..0.010;
        let frame = vec![wgpu_profiler::GpuTimerQueryResult {
            label: "Nautilus".into(),
            pid: 1,
            tid: std::thread::current().id(),
            time: Some(time),
            nested_queries: Vec::new(),
        }];
        assert!((profile_ms(&frame).unwrap() - 9.0).abs() < 1e-3);
    }
}

/// Fragment shader invocations per draw, for estimating what a frame costs
/// on the Pi without one: the driver here counts how many pixels each draw
/// shades, and `deploy/v3d-shaderdb/estimate.py` multiplies them by what the
/// Pi's compiler says each shader costs. Off unless [`start_counting`] turned
/// it on for this thread; drawing through [`counted_draw`] costs nothing then.
pub struct FragmentCounter {
    set: wgpu::QuerySet,
    /// Per draw: its label and the pixels it covers.
    labels: Vec<(String, u64)>,
}

/// Queries one frame can hold.
const COUNTED_DRAWS: u32 = 4096;

thread_local! {
    static COUNTER: std::cell::RefCell<Option<FragmentCounter>> = const { std::cell::RefCell::new(None) };
}

/// Start counting this thread's draws, if the device can.
#[cfg_attr(not(test), allow(dead_code))]
pub fn start_counting(device: &wgpu::Device) -> bool {
    if !device
        .features()
        .contains(wgpu::Features::PIPELINE_STATISTICS_QUERY)
    {
        return false;
    }
    let set = device.create_query_set(&wgpu::QuerySetDescriptor {
        label: Some("Fragment counts"),
        ty: wgpu::QueryType::PipelineStatistics(
            wgpu::PipelineStatisticsTypes::FRAGMENT_SHADER_INVOCATIONS,
        ),
        count: COUNTED_DRAWS,
    });
    COUNTER.with(|c| {
        *c.borrow_mut() = Some(FragmentCounter {
            set,
            labels: Vec::new(),
        })
    });
    true
}

/// Whether this thread is counting draws, for the Pi estimate.
pub fn counting() -> bool {
    COUNTER.with(|c| c.borrow().is_some())
}

/// The label of a probe draw: a pipeline that shades nothing, drawn just
/// before a real draw with the same geometry and depth test. Its count is
/// the pixels the real draw's shader runs for on the Pi (depth-rejected
/// ones excluded, discarded ones included), and becomes that draw's
/// `covered`.
const PROBE: &str = "\0probe";

/// Draw a probe (see [`PROBE`]) when counting.
pub fn probe_draw(
    pass: &mut wgpu::RenderPass<'_>,
    vertices: std::ops::Range<u32>,
    instances: std::ops::Range<u32>,
) {
    counted_draw(pass, PROBE, 0, vertices, instances);
}

/// Draw an indexed probe (see [`PROBE`]) when counting.
pub fn probe_draw_indexed(
    pass: &mut wgpu::RenderPass<'_>,
    indices: std::ops::Range<u32>,
    instances: std::ops::Range<u32>,
) {
    counted_draw_indexed(pass, PROBE, 0, indices, instances);
}

/// Draw, counting the fragments it shades under `label` (the pipeline's
/// label) when counting is on. `covered` is how many pixels the draw covers:
/// the driver here counts only the fragments that survive a discard, but the
/// Pi runs the whole shader for every pixel covered, discarded or not. 0
/// takes the probe drawn just before it, or with none, the fragments kept.
pub fn counted_draw(
    pass: &mut wgpu::RenderPass<'_>,
    label: &str,
    covered: u64,
    vertices: std::ops::Range<u32>,
    instances: std::ops::Range<u32>,
) {
    counted(pass, label, covered, |pass| pass.draw(vertices, instances));
}

/// [`counted_draw`] for an indexed draw, from the bound index buffer (base
/// vertex 0).
pub fn counted_draw_indexed(
    pass: &mut wgpu::RenderPass<'_>,
    label: &str,
    covered: u64,
    indices: std::ops::Range<u32>,
    instances: std::ops::Range<u32>,
) {
    counted(pass, label, covered, |pass| {
        pass.draw_indexed(indices, 0, instances)
    });
}

#[cfg(test)]
thread_local! {
    /// Parts of the labels of the draws left out (`skipped`).
    static SKIP: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(
        std::env::var("SOLAR_SKIP")
            .map(|s| s.split(',').filter(|p| !p.is_empty()).map(String::from).collect())
            .unwrap_or_default(),
    );
}

/// Leave out the draws whose labels contain any of `parts` (`skipped`).
#[cfg(test)]
pub fn skip(parts: &[&str]) {
    SKIP.with(|s| *s.borrow_mut() = parts.iter().map(|p| p.to_string()).collect());
}

/// Whether the benchmarks leave out the draws labelled `label`:
/// `SOLAR_SKIP=<parts of labels>`, comma separated, or `skip`, to time each
/// draw by what the frame is without it. Never in the app.
pub fn skipped(label: &str) -> bool {
    #[cfg(test)]
    {
        SKIP.with(|s| s.borrow().iter().any(|part| label.contains(part.as_str())))
    }
    #[cfg(not(test))]
    {
        let _ = label;
        false
    }
}

/// Make any draw with `draw`, counted as [`counted_draw`] counts its own.
pub fn counted(
    pass: &mut wgpu::RenderPass<'_>,
    label: &str,
    covered: u64,
    draw: impl FnOnce(&mut wgpu::RenderPass<'_>),
) {
    if skipped(label) {
        return;
    }
    COUNTER.with(|c| {
        let mut c = c.borrow_mut();
        match c.as_mut() {
            Some(counter) if (counter.labels.len() as u32) < COUNTED_DRAWS => {
                let index = counter.labels.len() as u32;
                counter.labels.push((label.to_string(), covered));
                pass.begin_pipeline_statistics_query(&counter.set, index);
                draw(pass);
                pass.end_pipeline_statistics_query();
            }
            _ => draw(pass),
        }
    });
}

/// The counts since the last call: each draw's label, the pixels it covers
/// and the fragments it kept, in order. Waits for the GPU.
#[cfg_attr(not(test), allow(dead_code))]
pub fn take_counts(gpu: &Graphics) -> Vec<(String, u64, u64)> {
    COUNTER.with(|c| {
        let mut c = c.borrow_mut();
        let Some(counter) = c.as_mut() else {
            return Vec::new();
        };
        let n = counter.labels.len() as u32;
        if n == 0 {
            return Vec::new();
        }
        let size = n as u64 * 8;
        let resolve = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Fragment counts"),
            size,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let read = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Fragment counts read"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.resolve_query_set(&counter.set, 0..n, &resolve, 0);
        encoder.copy_buffer_to_buffer(&resolve, 0, &read, 0, size);
        gpu.queue.submit([encoder.finish()]);
        let slice = read.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
        let values: Vec<u64> = match slice.get_mapped_range() {
            Ok(data) => bytemuck::cast_slice(&data).to_vec(),
            Err(_) => vec![0; n as usize],
        };
        let labels = std::mem::take(&mut counter.labels);
        let mut out = Vec::new();
        let mut probed = None;
        for ((label, covered), kept) in labels.into_iter().zip(values) {
            if label == PROBE {
                probed = Some(kept);
                continue;
            }
            // A draw with no probe and no count of its own covers what it
            // kept: exact for a shader that cannot discard.
            let covered = probed
                .take()
                .unwrap_or(if covered == 0 { kept } else { covered });
            out.push((label, covered, kept));
        }
        out
    })
}
