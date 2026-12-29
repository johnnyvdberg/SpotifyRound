# Benchmarking and visual checks

Everything here is an `#[ignore]`d test (it needs a GPU, writes files or takes minutes) or a script in
`deploy/` that drives one. Run a test with
`cargo test --release <path> -- --ignored --nocapture`, or on the Pi with the test binary from
`deploy/build-for-pi.sh --tests`, or CI's build fetched with `deploy/fetch-pi-build.sh` (see the
README): `./spotify-round-tests <path> --ignored --nocapture`.

Plain `cargo test` needs no GPU: it validates every shader with naga and checks that each uniform
block's Rust struct matches the shader's layout (`src/shader_check.rs`).

Results and the decisions they led to are in [perf/](perf/): [perf-bottlenecks.md](perf/perf-bottlenecks.md)
and [pipeline-optimization.md](perf/pipeline-optimization.md) for the Nautilus,
[solar-perf-plan.md](perf/solar-perf-plan.md) for the Solar tour, [kiosk-ui-cost.md](perf/kiosk-ui-cost.md)
for the UI and compositor, and [feature-costs.md](perf/feature-costs.md) for the per-feature table.

## What the Pi's GPU can afford

The Pi 5's VideoCore VII (V3D) is short of arithmetic: about 46 billion shader operations a second,
so a full-screen pass at 1080 × 1080 costs roughly `instructions per pixel × 0.025 ms`, and a shader
too large for its registers runs at half the thread count and pays more besides. Passes, blending
and buffer uploads are cheap by comparison. The Pi has no timer queries, so GPU time there is read
from the V3D's own counters, and on a desktop from wgpu-profiler (`SPOTIFY_ROUND_PROFILE=1`).

The display runs on Vulkan by default; the tests and benchmarks run headless on the Pi's OpenGL ES
driver, which is faster there because it has early-Z (see [architecture.md](architecture.md)).
`WGPU_BACKEND=vulkan` or `gl` picks one.

## Which tool for which question

| Question | Use |
| --- | --- |
| Did my shader change make anything slower on the Pi? | `deploy/v3d-shaderdb/check.sh` (no Pi needed) |
| How long will a Nautilus or solar frame take on the Pi, and which draws cost most? | `deploy/pi-estimate.sh` (no Pi needed) |
| How long does a frame really take on the Pi? | `deploy/live-pi.sh` (as the kiosk) |
| How does every scene perform on this Pi, end to end? | `deploy/benchmark.sh` on the Pi, or **Run benchmark** in the screensaver chooser (below) |
| Is the Nautilus slower than before, anywhere? | `deploy/bench-pi.sh run` / `compare` (`hotspots`) |
| What does each Nautilus feature cost? | `deploy/bench-pi.sh features` (`feature_costs::features`) |
| Where does a solar jump's time go? | `solar::tests::jump_costs` |
| What did my change do to how it looks? | `deploy/shots.sh run` / `compare`, the solar screenshot tests |

## The in-app benchmark

**Run benchmark**, at the foot of the screensaver chooser (swipe down on the player), runs the app's
own renderers, on the display, through everything they show, and writes a report: no test binary
and no SSH needed. It is deterministic: every scene is drawn on one seed (`diagnostics::SEED`) and
every step at a fixed moment, so two runs, before and after a change or on two Pis, draw the same
frames and can be compared step by step.

| Scene | Steps |
| --- | --- |
| Earth | six moments of its turn |
| Nautilus | every sea of the circuit, halfway through its leg; then the salon: a leg from the bow window, one from the stern, and the first crossing as the shutters close and with them all shut; and every other moment the shutters are partly shut, closing and opening, at each change of window (the voyage's slowest frames) |
| Solar | every stretch of the first tour with a starbase; every stage of its visit (the long ones three times); both moments of every encounter; a high orbit of every kind of world any tour orbits, from the four systems that cover them |
| Observatory | every target, settled |
| Microscope | every slide, under both objectives |
| Porthole | every condition, a quarter of a minute into its first stop; every other view it is drawn with (by night, under the moon or the aurora, the glass wet, lightning, green water, the mist), since each has a pipeline, and a cost, of its own; every sight, as it shows; a change of weather to each kind of cloud, its bake among the frames timed; the barometer open over an aurora |

Each step waits for its scene to finish loading (maps, meshes, starfields: `Visual::loading`) and
draws 8 frames to warm up, shown as it goes with the step named on the HUD. Then the HUD is cleared
and nothing is shown, so the UI does not redraw while the step is timed, and 60 frames are drawn
one at a time, each waited for on the GPU before the next begins. Frames are therefore timed
without overlap: the figures are each frame's full cost, not the throughput of a pipelined 60 Hz
loop. A step whose frame takes half the budget or more is then played as the app plays it: shown at
60 Hz, two frames in flight, the HUD (and for the barometer's step, the barometer) drawn over it.
The rate it keeps is `live_fps`, what the frame-rate readout would say; `live_gpu_ms` is the GPU's
render time a frame with the UI's in it. A scene can be under 16.7 ms by itself and still miss
refreshes there. Recorded per frame: the thread's time recording it, the time from submission until the GPU is
done (on the Pi this includes the handover to the UI thread, which submits), and the whole. Per
step: the V3D's binning and render engine busy time per frame (`gpu_stats`; on a desktop with `SPOTIFY_ROUND_PROFILE=1`, timer queries: the Nautilus' pass, the globe's frame, a lens scene's layer and frame, the solar
tour's streaming, star bake and frame), frames over 16.7 ms and over 33.3 ms, the load time, and the SoC's temperature, CPU,
V3D and core clocks and throttling flags (`vcgencmd`, if installed). Per run: an idle baseline of
the GPU's busy time a second with nothing drawn (the UI's own share), the build, and the CPU
governor.

The report is `diagnostics/bench-<unix time>.json` beside the config file (every frame's raw
figures, for analysis) and a `.csv` with a row a step. When it finishes, the HUD shows the path and
each scene's mean and its step with the lowest frame rate for twenty seconds. Leaving the visualizer stops the run and writes
what it has, marked `aborted`. A run takes a few minutes, most of it the solar tour's maps being
painted for each new system. `visuals::tests::benchmark_plans` walks every scene's plan headless and
checks it is the same twice.

For figures you can trust: run on the release build, with the Pi cool and on its own power supply
(check `throttled` is `0x0` throughout, and that `temperature_c` does not climb past about 80 °C), and
compare runs of the same `format`.

### Hands off: `deploy/benchmark.sh`

On the Pi, over SSH, `deploy/benchmark.sh --fetch` fetches CI's build of the checkout's commit, runs
the benchmark on it and prints the figures beside the last run's; nobody has to touch the screen. It
does what the paragraph above asks for. It refuses to start while the Pi throttles; stops the kiosk
and waits until the Pi has cooled (50 °C) and nothing else keeps the CPU busy; holds the fan at full
speed; runs the benchmark *as* the kiosk, in its session and compositor; stops if the Pi throttles or
passes 80 °C; and puts the fan and the kiosk back however it ends. The kiosk's own installed build
is not changed. `--installed` measures that build, `--against OLD.json` picks the report to compare
with, `--help` has the rest. It takes about ten minutes and exits non-zero if the run failed or its
figures are doubtful.

`deploy/benchmark-report.py REPORT.json` prints the same figures for any report: each scene, every
step below 60 fps as the kiosk shows it, and every step that changed.

Underneath is `spotify-round benchmark`, which works on any machine: the app with nothing playing, no
Spotify and no Home Assistant, that starts the benchmark once its scenes are built and have settled,
does not stop for a tap, prints the report's path and quits (non-zero if there is no whole report).

### Profiling the benchmark: Tracy and a CPU flame graph

While the benchmark runs, and only then, the app profiles itself (`src/profiling.rs`, the
`profiling` feature, on by default):

- **CPU flame graph.** A sampling profiler (pprof, about 1 kHz, every thread) writes
  `bench-<time>-cpu.svg` beside the report, a flame graph to open in a browser, and
  `bench-<time>-cpu.folded`, folded stacks for [speedscope](https://www.speedscope.app) or
  inferno. The report's `profile` field names them. Build with `debug = "line-tables-only"` in
  the profile for line numbers in inlined code.
- **Tracy.** Every `tracing` span becomes a Tracy zone, and every benchmark frame a frame mark:
  - the step;
  - each frame's render and its wait for the GPU;
  - each scene's build;
  - the Nautilus' build, terrain, order, sort, stage, upload, encode and submit, and every world
    placer by name;
  - the solar tour's catch-up, streaming, drawing and HUD;
  - the globe's uniforms, its drawing and its one bake at build;
  - the porthole's uniforms, its sights (planning them and placing their shapes), its bake and
    its drawing; the observatory's uniforms, its bake and its drawing; the microscope's uniforms
    and its drawing;
  - the model libraries, artwork decoding, Spotify calls, and the UI thread's tick and ring.

  Tracy's client starts with the first benchmark and sends nothing until a viewer connects. Either
  run the [Tracy profiler](https://github.com/wolfpld/tracy/releases) on your computer and connect
  to the Pi's address while the benchmark runs, or record it on the Pi and open the file later:

  ```sh
  tracy-capture -o bench.tracy -a 127.0.0.1   # on the Pi, then start the benchmark
  ```

  The Tracy viewer's version must match the client's protocol, Tracy 0.15 (`tracy-client-sys` 0.31;
  the 0.12 in `Cargo.toml` is `tracing-tracy`'s own version).
  Tracy's own sampling and context switches need root or `kernel.perf_event_paranoid` lowered;
  without them the zones still work.

Outside a benchmark each span costs a check of one flag, and no profiler thread or socket exists.
To add a span, write `tracing::trace_span!("name")` around a stretch of work, or use
`profiling::Phase` for a run of stretches one after another. Don't put one around each object in a
hot loop. `cargo build --no-default-features --features skia,femtovg` leaves profiling out
entirely.

## Before committing a shader change

**`deploy/v3d-shaderdb/check.sh`** compiles every pipeline of the globe, the dive and the Solar tour
with the Pi 5's own compiler (the Pi OS release of Mesa in Docker, with its V3D noop `drm-shim`), and
fails if any shader runs at fewer threads than in `deploy/v3d-shaderdb/baseline.txt` or starts
spilling (the cliff a change can fall off with no visible difference in the code), grew by more
than a quarter (growth under the cliffs is still paid for every pixel or vertex, and is how they
are reached), or is over its stage's budget (`BUDGET` in `check.py`: 1250 fragment, 1300 vertex,
750 binning instructions; one-off bakes are exempt). CI runs it on every change to `src/`
(`.github/workflows/shaders.yml`). `check.sh . --update` accepts a new baseline, growth and all;
make that a decision.

Keeping shaders small. What has grown them, and what fixed it:

- A branch for one kind of object in a pipeline every object uses. The compiler cannot drop it,
  so every vertex pays for it: the salon's lighting nearly doubled every lit model's vertex
  shader; the bubbles' path did the same to every sprite's. Give that kind its own pipeline
  (an `override` it branches on, the instances sorted or flagged so the CPU draws them apart):
  `SALON` in `scene.wesl`, `MODEL == 9` for the starbase's orbiters.
- Work that is the same for every vertex of an item, in its vertex shader. The Pi runs a vertex
  shader for every vertex, and twice (binning, then drawing), so do it once a frame in a compute
  pass (`PerItem` in `dive3d/mod.rs`) and let the draw read the result as its instances:
  `cs_sprites` works out each sprite's path, light and fade (`vs_sprite` only places the
  corners), `cs_pose` folds whatever moves a whole model into its matrix (a hinged shell or a
  beating flipper then draws through the still pipeline).
- Work that is the same for every vertex near the same place. The seabed's point lights were a
  loop over four lights at every terrain vertex; `FloorLight` draws the floor from above into a
  map each frame and splats each light over its reach onto it, and `vs_terrain` reads one texel
  (`floor_light`). The cost follows the lights' footprints, not the vertices, and every light
  counts. Mind the map's resolution: at the finest seabed spacing (512 texels a side) the jellies'
  wide lights made the splat cost about eighty times the loop it replaced; at 128 it is about
  three times the loop in the brightest seas (79 instructions a texel, the light's constants
  worked out once in `vs_light_splat`), and with no light near the map is not drawn. The floor
  under it is drawn again only when the map moves a texel or its tiles change. The same pass writes a second
  map of the low lights alone (those within about a metre of the floor, and every floor glow),
  with the floor's height in alpha, which the models read once a vertex
  (`model_floor_light`): about 50 more instructions in every model vertex shader, no thread
  or spill lost, and those lights no longer take places in the models' four-light loop.
  Small glows on the floor (`Frame::floor_glow`, `Light::floor_only`) go to the map alone:
  a light of range 0.5 covers about 250 texels, so dozens cost less than one jelly, and they
  never crowd the big lights out of the eight the models take.
- A per-vertex test written as an `if`. The salon's cull of the sprites cost 125-240 vertex
  instructions as a branch and almost nothing as arithmetic (`step`, pushing `z` behind the eye).
- A function worked out several times over in one invocation. The city bake summed four calls of
  its texel function a mip level, which the compiler unrolled into 3756 instructions and 188 spills;
  now level 0 is worked out once a texel and the mips are box-filtered from it (`stream::MipChain`).
- To try a fix without the full run, wrap the entry point in a lab shader and compile variants
  in seconds: `docs/perf/solar-lab/`. Behind a proxy (`HTTPS_PROXY` set) the image's build and
the test run go through it, on the host's network, and the CA in `SHADERDB_CA` (by default
`SSL_CERT_FILE`) is trusted inside, for proxies that intercept TLS. The Docker daemon must be
running (`dockerd &` as root in a container). `shaderdb.sh <checkout>` prints each shader's
instructions, threads and spills by pipeline label and entry point; `compare.py a.txt b.txt` shows
what changed between two checkouts. Its numbers match the Pi's own `V3D_DEBUG=shaderdb` shader for
shader.

The check gets its pipelines by running `globe::tests::the_frame_is_round`,
`dive3d::tests::previews` (one frame of every sea) and `solar::tests::frame_time` (every key
moment) under the shim, so those tests must keep drawing every pipeline the app uses.

## Estimating the Pi without a Pi

**`deploy/pi-estimate.sh`** runs `dive3d::tests::pi_estimate` (three moments of every sea) and
`solar::tests::pi_estimate` (each key moment of the solar tour), which count every draw's fragments
with pipeline statistics queries (Mesa's lavapipe has them) under its pipeline's label, and costs
them with the shader-db baseline: milliseconds a frame per moment, the heaviest draws, and what
streaming maps adds. A draw whose shader can discard is preceded by a probe, a draw of the same
geometry that shades nothing, so it is priced for every pixel it covers, as the V3D runs it.
`PI_ESTIMATE_SCENES=dive3d` prices one scene.

The estimate prices shader instructions only, not the rasteriser, the tile buffer or texture
stalls: for the Nautilus it comes to about two thirds of the render engine time the Pi measures
(about 4 ms a sea against the 6.4 ms median in `perf/perf-bottlenecks.md`). Read it for which
draws dominate a frame and for before and after, not as the frame time. It prints a floor beside each estimate: on the V3D a `discard` does not stop the
shader, but work inside an `if` is skipped for 16-pixel groups that all leave it. `--ms-per-inst`
(0.025, from `gpu_cost` on the Pi) sets the scale; one real measurement calibrates it.

## Measuring on the Pi

| Test or script | Use it for |
| --- | --- |
| `gpu_cost::videocore_vii` | Asserting the headless adapter really is the Pi 5's V3D. Run it before trusting any Pi measurement. |
| `gpu_cost::gpu_cost` | The GPU's basic costs (per instruction, pass, blend, upload). Re-run after a Mesa upgrade to recalibrate `--ms-per-inst`. |
| `gpu_cost::adapter_report` | What the adapter offers: backend, features, limits, texture formats. Run once per backend after a driver or wgpu upgrade. |
| `v3d_perf::tests::v3d_perf_counters` | Lists the V3D's performance counters, when choosing which to read. |
| `deploy/live-pi.sh` | The real frame time and GPU queue time, running the build *as* the kiosk (a second client on top of cage would add compositing the kiosk never pays). |
| `deploy/bench-pi.sh run TAG` / `compare A B` | The Nautilus regression bench: `dive3d::tests::hotspots` at several seeds and places in every sea, CSV per run, two runs side by side. |
| `deploy/bench-pi.sh features TAG` | `dive3d::feature_costs::features`: every pass, model group, sprite and scenery element priced where it is in view; the table goes into [feature-costs.md](perf/feature-costs.md). |

## Timing on any machine

Desktop numbers are only good relative to another run on the same machine.

| Test | Use it for |
| --- | --- |
| `globe::tests::frame_time` | The globe: map decoding, then a run of frames. |
| `dive3d::tests::frame_time` | The Nautilus, a line per sea. Quick before/after check. `DIVE3D_SKIP`, `DIVE3D_SKIP_EFFECTS` and `DIVE3D_SKIP_ELEMENTS` leave parts out without a rebuild. |
| `dive3d::tests::hotspots` | The same at chosen seeds and places in each leg (`DIVE3D_HOTSPOT_*`), for regressions a leg average hides. |
| `dive3d::tests::effect_cost` | Every pass, probe and lighting path, timed in pairs against the full frame so drift cancels, with a noise-floor row. For alternative shader paths; `features` is for what the viewer sees. |
| `dive3d::tests::fixed_cost` | The CPU side of an empty frame: scene build, tiles, staging, submission. |
| `dive3d::tests::cpu_cost` | CPU work only (caustics, a visit's seabed, the scene build), no GPU. |
| `dive3d::tests::coverage` | How many pixels each part of the frame shades. |
| `solar::tests::frame_time` | Solar: streaming the first planet, then every key moment of seed `SWEEP_SEED` (default 5). With `SWEEP_STEP=<s>` it sweeps the whole visit instead (`SWEEP_FROM`, `SWEEP_TO`, `SWEEP_DRIVE`), printing each frame's phase and draws. |
| `solar::tests::jump_costs` | Each draw of a jump, encounter by encounter (`SOLAR_ENCOUNTERS`), with each part left out in turn. |
| `lens::tests::frame_time` | The observatory, the microscope and the porthole, a frame every two seconds through several targets, slides and stops, then every target and every slide at each objective alone. Also what shader-db compiles their pipelines from. |
| `solar::stream::tests::gallery` | One world of each kind painted alone, with the frames and time each map pass took. |

`SPOTIFY_ROUND_SCENE=globe|nautilus|solar|observatory|microscope|porthole` with `SPOTIFY_ROUND_FULL_SPEED=1` runs the app on one
scene as fast as it goes and logs the frame rate; `DIVE3D_STATS=1` logs the dive's draw counts.

## Screenshots and reference sheets

| Test or script | Writes |
| --- | --- |
| `deploy/shots.sh run NAME` / `compare A B` | Every place of `dive3d::places::all` (`dive3d::tests::screenshots`), and an HTML page of before, after and the difference, most-changed first. `shots.sh pi` renders them on the Pi's driver. |
| `dive3d::tests::models_sheet` | every model alone before the window, in a labelled grid (`DIVE3D_MODELS=models.png`, `DIVE3D_MODELS_ONLY=…`). |
| `dive3d::tests::scenes_sheet` | `docs/dive3d-scenes.png` and `.html` (`DIVE3D_SHEET=docs/dive3d-scenes.png`). |
| `dive3d::tests::quality_sheet` | `docs/dive3d-lighting.png`, the same scenes under each lighting path. |
| `dive3d::tests::previews` | One frame of every sea to `DIVE3D_PREVIEW_DIR`; also what shader-db compiles from. |
| `dive3d::helm::survey::survey` | A log of the helm's voyages (`HELM_LOG_DIR`), for checking clearances. |
| `globe::tests::previews` | Globe frames to `GLOBE_PREVIEW_DIR`. |
| `observatory::tests::previews`, `microscope::tests::previews` | Every target and every slide (at both objectives), a cloudy night and each kind of passer, to `LENS_PREVIEW_DIR`. Sources of `docs/observatory.jpg` and `docs/microscope.jpg`. |
| `porthole::tests::previews` | Every condition, a day at every twentieth, the mists, the gale's lightning and green water, and every sight, to `LENS_PREVIEW_DIR`. Source of `docs/porthole.jpg`. |
| `visuals::tests::picker_thumbnails` | The screensaver picker's round windows, a frame of each scene in its bezel, into `ui/images/scenes/`. Run it again when a scene's look changes. |
| `solar::tests::screenshots` | Every key moment of seeds `SOLAR_SHOTS_SEEDS` (default 0,1,2,5) with a contact sheet and the HUD in `hud.txt`; `SOLAR_SHOTS=low` filters by name. |
| `solar::tests::{warps, spools, drop_outs, relay_crossing}` | Each drive jumping, starting up and dropping out; a jump through a relay. Source of `docs/solar-warps.jpg`. |
| `solar::tests::{encounters, battles, fleets, hive_cubes, asteroid_fields, fluxes}` | Each encounter between the stars, a row each. Sources of the `docs/solar-*.jpg` sheets. |
| `solar::tests::planet_gallery` | Every kind of world, close up and from orbit. |
| `ui::preview::render_design_previews`, `render_console_previews` | The real UI and the ship's terminal through the software renderer, into `target/preview/`. |

Solar shots go to `SOLAR_SHOTS_DIR` (default `target/solar-shots`). Before-and-after comparisons
belong in a commit message or a PR, not in `docs/`.

## Shader experiments

`shader_lab::tests::dump` writes the linked shader sources to `SHADER_DUMP_DIR` as starting points;
`shader_lab::tests::compile` compiles the variants in `SHADER_LAB_DIR` so shader-db can cost them.
[perf/solar-lab/](perf/solar-lab/) holds two such variants and `run-lab.sh`.

## Merged or removed

- `dive3d::tests::frame_cost` is gone: `effect_cost` times the same variants, paired against the
  full frame so drift cancels. Its half-float sea comparison settled the sea's format long ago.
- `solar::tests::frame_sweep` is now `solar::tests::frame_time` with `SWEEP_STEP` set.
