//! Profiling during a benchmark run, and only then: [`start`] turns on
//!
//! - **Tracy** (<https://github.com/wolfpld/tracy>): every `tracing` span in
//!   the app becomes a zone, and each benchmark frame a frame mark. Connect
//!   the Tracy profiler to the Pi while the benchmark runs, or record it on
//!   the Pi with `tracy-capture -o run.tracy`; the client starts with the
//!   first benchmark and then waits for a viewer (`ondemand`), sending
//!   nothing until one connects.
//! - **A sampling CPU profiler** (pprof, about 1 kHz, every thread), whose
//!   flame graph and folded stacks go beside the benchmark's report:
//!   `bench-<time>-cpu.svg` to open in a browser, `bench-<time>-cpu.folded`
//!   for speedscope or inferno.
//!
//! Outside a benchmark the spans cost a check of one flag each and record
//! nothing, and no profiler thread or socket exists. Built without the
//! `profiling` feature, [`start`] does nothing.
//!
//! Spans: use `tracing::trace_span!` (or `info_span!` where the log should
//! see it too) around a stretch of work, and [`Phase`] for a run of stretches
//! one after another. Not per object in a hot loop: a span costs about as
//! much as a few hundred instructions while profiling.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use tracing::Span;
use tracing::span::EnteredSpan;

/// Whether a benchmark is being profiled.
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// The Tracy layer for the subscriber: none until the first [`start`], and
/// passing spans only while profiling.
#[cfg(feature = "profiling")]
pub fn layer<S>() -> impl tracing_subscriber::Layer<S>
where
    S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
{
    use tracing_subscriber::Layer;
    let (layer, handle) = tracing_subscriber::reload::Layer::new(None::<tracing_tracy::TracyLayer>);
    let _ = START_TRACY.set(Box::new(move || {
        // Creating the layer starts Tracy's client.
        if let Err(err) = handle.modify(|l| {
            l.get_or_insert_with(tracing_tracy::TracyLayer::default);
        }) {
            tracing::warn!(%err, "cannot start Tracy");
        }
    }));
    layer.with_filter(tracing_subscriber::filter::filter_fn(|_| active()))
}

#[cfg(not(feature = "profiling"))]
pub fn layer<S: tracing::Subscriber>() -> impl tracing_subscriber::Layer<S> {
    tracing_subscriber::layer::Identity::new()
}

#[cfg(feature = "profiling")]
type Starter = Box<dyn Fn() + Send + Sync>;
#[cfg(feature = "profiling")]
static START_TRACY: std::sync::OnceLock<Starter> = std::sync::OnceLock::new();

/// A benchmark being profiled; [`Session::finish`] writes what it found.
pub struct Session {
    #[cfg(all(feature = "profiling", unix))]
    cpu: Option<pprof::ProfilerGuard<'static>>,
}

/// Start profiling: Tracy's spans on, and the CPU sampled.
pub fn start() -> Session {
    #[cfg(feature = "profiling")]
    if let Some(start) = START_TRACY.get() {
        start();
    }
    ACTIVE.store(true, Ordering::Relaxed);
    tracing::info!("profiling the benchmark");
    Session {
        #[cfg(all(feature = "profiling", unix))]
        cpu: pprof::ProfilerGuardBuilder::default()
            .frequency(997)
            // Unwinding through these from a signal handler can deadlock.
            // In libffi, which every Wayland call goes through, it can crash:
            // its assembly moves the stack to where the unwinder reads junk.
            .blocklist(&["libc", "libgcc", "pthread", "vdso", "libffi"])
            .build()
            .map_err(|err| tracing::warn!(%err, "cannot sample the CPU"))
            .ok(),
    }
}

/// A frame boundary for Tracy, while profiling.
pub fn frame() {
    #[cfg(feature = "profiling")]
    if active()
        && let Some(client) = tracing_tracy::client::Client::running()
    {
        client.frame_mark();
    }
}

impl Session {
    /// Stop, and write the CPU profile as `<stem>-cpu.svg` and
    /// `<stem>-cpu.folded`; the files written.
    pub fn finish(self, stem: &Path) -> Vec<PathBuf> {
        ACTIVE.store(false, Ordering::Relaxed);
        #[allow(unused_mut)]
        let mut written = Vec::new();
        #[cfg(all(feature = "profiling", unix))]
        if let Some(guard) = self.cpu {
            match guard.report().build() {
                Ok(report) => written.extend(write_cpu(&report, stem)),
                Err(err) => tracing::warn!(%err, "no CPU profile"),
            }
        }
        #[cfg(not(all(feature = "profiling", unix)))]
        let _ = stem;
        written
    }
}

#[cfg(all(feature = "profiling", unix))]
fn write_cpu(report: &pprof::Report, stem: &Path) -> Vec<PathBuf> {
    let mut written = Vec::new();
    let with = |suffix: &str| {
        let mut name = stem.file_name().unwrap_or_default().to_owned();
        name.push(suffix);
        stem.with_file_name(name)
    };
    let svg = with("-cpu.svg");
    match std::fs::File::create(&svg).map(|file| report.flamegraph(file)) {
        Ok(Ok(())) => written.push(svg),
        Ok(Err(err)) => tracing::warn!(%err, "writing the flame graph"),
        Err(err) => tracing::warn!(%err, "writing the flame graph"),
    }
    let folded = with("-cpu.folded");
    if std::fs::write(&folded, folded_stacks(report)).is_ok() {
        written.push(folded);
    }
    written
}

/// The samples as folded stacks, `thread;outer;…;inner count` a line, root
/// first: what speedscope and inferno read.
#[cfg(all(feature = "profiling", unix))]
fn folded_stacks(report: &pprof::Report) -> String {
    let mut lines: Vec<String> = report
        .data
        .iter()
        .map(|(frames, count)| {
            let mut stack = vec![frames.thread_name_or_id()];
            for frame in frames.frames.iter().rev() {
                for symbol in frame.iter().rev() {
                    stack.push(symbol.name().replace(';', ":"));
                }
            }
            format!("{} {count}", stack.join(";"))
        })
        .collect();
    lines.sort();
    lines.join("\n") + "\n"
}

/// One stretch of work after another, each its own span: [`Phase::next`]
/// closes the last and opens the next.
pub struct Phase(Option<EnteredSpan>);

impl Phase {
    pub fn new(first: Span) -> Self {
        Self(Some(first.entered()))
    }

    pub fn next(&mut self, span: Span) {
        self.0 = None;
        self.0 = Some(span.entered());
    }

    pub fn end(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session samples the CPU and writes its flame graph and folded
    /// stacks, the busy function among them; and turns the spans off again.
    #[cfg(all(feature = "profiling", unix))]
    #[test]
    fn a_session_writes_the_cpu_profile() {
        #[inline(never)]
        fn spin_for_the_profiler(until: std::time::Instant) -> u64 {
            let mut x = 1u64;
            while std::time::Instant::now() < until {
                for _ in 0..10_000 {
                    x = std::hint::black_box(x.wrapping_mul(6364136223846793005).wrapping_add(1));
                }
            }
            x
        }
        let dir = std::env::temp_dir().join(format!("profiling-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let session = start();
        assert!(active());
        spin_for_the_profiler(std::time::Instant::now() + std::time::Duration::from_millis(400));
        let written = session.finish(&dir.join("bench-1"));
        assert!(!active());
        let names: Vec<_> = written
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["bench-1-cpu.svg", "bench-1-cpu.folded"]);
        let folded = std::fs::read_to_string(dir.join("bench-1-cpu.folded")).unwrap();
        assert!(folded.contains("spin_for_the_profiler"), "{folded}");
        assert!(
            std::fs::metadata(dir.join("bench-1-cpu.svg"))
                .unwrap()
                .len()
                > 1000
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
