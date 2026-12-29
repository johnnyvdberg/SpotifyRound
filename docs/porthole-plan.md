# Plan: the porthole scene

A new idle scene: the sea and the sky through a ship's porthole, over a voyage. It is built the
way the observatory and the microscope now are (`src/lens.rs`):
- the round panel, drawn as a polygon round the field stop with the corners cleared;
- a bake for whatever stays put;
- a pipeline specialised to each kind of view, every one under the shader-db budget;
- short lists of what reaches each pixel.

## Decisions (from the user)

- **A day lasts 30 minutes.** The sun, or the moon, moves continuously through dawn, day, dusk and
  night over 30 minutes, then the next day begins. Each condition is picked from those that suit
  the time of day (fog in the morning, squalls and gales by day, landfall at sunset, moonlit
  nights). This replaces the free shuffle.
- **Just the outside.** No cabin, no wood panelling and no lamp. The panel shows only the view
  out, with the round edge and the glass; the corners are cleared, as in the other lens scenes.
  This is read as no brass rim either; a thin glass edge only.

## The day

At 30 minutes a day, the sun moves about 12° a minute, so a sky baked once a stop would go
stale.
- **Live each frame:** the sky's gradient, the sun or moon disc and their glow. These are
  cheap and analytic.
- **Baked, rarely:** the clouds, silhouettes and stars go into a wide strip, re-baked each stop
  and again every ~20 s of daylight change. The bake's light colour is the strip's only
  time-dependent input, so it can be re-baked a band at a time over several frames to keep each
  frame even.
- **The shape of a day** (fractions of 30 min):
  - dawn 0–0.1
  - morning 0.1–0.35
  - midday 0.35–0.55
  - afternoon 0.55–0.7
  - dusk 0.7–0.8
  - night 0.8–1.0

## Conditions

Each stop holds about 100 s, then the weather changes. The list of conditions:

| Condition | When | Sky | Sea | Live detail |
|---|---|---|---|---|
| Calm dawn | dawn | low sun, pink to gold | long glassy swell | sun glitter, gulls |
| Trade winds | morning, midday | blue, cumulus | deep blue, whitecaps | flying fish, spray |
| Squall | midday, afternoon | grey wall coming in | darkening, streaked | rain on the glass, drops running down |
| Gale | midday, afternoon, night | dark, torn cloud | grey-green, breaking crests | green water over the glass, lightning |
| Fog | dawn, morning, night | white-grey | fading out within metres | lighthouse beam sweeping |
| Moonlit night | night | stars, moon | moon glitter | glowing wake |
| High latitude | morning to dusk, night (aurora) | pale, low sun | steel-blue | icebergs, aurora |
| Sunset landfall | dusk | orange | gold | island silhouette, a distant ship's lights |

**The ship's motion.** A slow roll and pitch tilt and shift the horizon. It is computed on the
CPU from the condition's swell, like the observatory's mount wander. In the gale the roll is
large, and the waterline sometimes rises over the glass.

## How it is drawn

There is one draw a frame, from one uniform block, on the existing `Lens` code: the polygon,
the pipeline variants and the bake.

1. **The edge.** A soft field stop with a thin glass bevel, analytic. No rim texture is needed
   now that there is no brass.
2. **The sky.**
   - Live: the gradient, the sun or moon and its glow.
   - Baked: the clouds, far silhouettes (islands, a lighthouse tower, icebergs) and the stars.
     The strip is wider than the view, and clouds drift by sliding across its margin.
3. **The sea, live.**
   - Each pixel's view ray is intersected with the sea plane.
   - Wave normals come from a small tileable map baked once, read at two scales scrolling in
     different directions.
   - The sea reflects the sky, with the sun's or moon's glitter and whitecaps where the waves
     are steep (the threshold depends on the condition).
   - Haze towards the horizon.
   - No per-pixel noise each frame: two texture reads and arithmetic.
4. **What moves, as short lists.**
   - **Raindrops and streaks:** up to 64, simulated on the CPU running down the glass. Each
     square of an 8×8 grid gets a 64-bit mask of what reaches it, as the microscope does
     (`microscope::tiles`).
   - **Refraction through drops:** a pixel under a drop evaluates the scene at a bent view
     direction. It stays one pass.
   - **Sights:** see below.
5. **The glass.** A faint salt crust and smears, as cheap analytic noise or a small baked
   texture. In the gale, green water floods the glass for a second or two now and then: a
   tint, a moving foam edge, bubbles.
6. **Changes of weather** hide the bake, as the observatory's dark slew does.
   - Over a few seconds the glass mists over: a milky blend and a blur stand-in.
   - The next sky is baked behind it.
   - The mist clears from the edges inward.
   - Built: mist forms over the last 4 s of a stop and clears from the rim inward over the
     first 5 s of the next, its colour turning from the old condition's light to the new.
     The stars fade out before it and in after, so the misted pipelines (`MIST`) leave them
     out; the aurora has its own flag (`AURORA`) and stays.
7. **Pipelines.**
   - Many small pipelines rather than branches in one: one per condition and per what is
     in view (the sun's disc, the moon, the stars, drops on the glass, the gale's
     lightning or green water), specialised with overrides; only the combinations
     the day brings are built (`Pipeline::all`). Sights add a mask like the
     microscope's `KINDS`.
   - The bake is split the same way: the cloud strip and the wave tile are separate
     entry points, each drawn into its own rectangle, and the tile only once.
   - Each must be under 1,250 FS instructions with no spills, checked by
     `deploy/v3d-shaderdb/check.sh`.
   - Bake entry points must be named `fs_bake_*`, which the budget exempts.

## Sights

They are scheduled like the observatory's passers. Each is drawn as a short list of simple
moving shapes, so a sight costs pixels only where it is.

| Sight | When | How rare | What happens |
|---|---|---|---|
| Gulls following the ship | day, near land | common | 3–6 birds wheeling and hanging on the wind, dropping to the water now and then |
| Flying fish | trade winds | common | a school breaks the surface and glides 20–50 m in skimming arcs, ripples where they touch |
| A passing ship | any but gale | common | a tall ship under sail, a steamer trailing smoke or a trawler with gulls; crosses over a minute, navigation lamps at night |
| Dolphins | day, night | uncommon | a pod porpoising alongside, arcs and splashes; trails glow at night |
| Whale spout and back | day, fog, high latitude | uncommon | a blow, the dark back rolling over, the flukes lifting as it dives |
| A whale breaching | trade winds, dusk | rare | the whole body out of the water, the turn and the white crash, spray drifting |
| Albatross | trade winds, gale | uncommon | long glides without a wingbeat, banking along wave faces |
| Gannets diving | day, near land | uncommon | birds folding into darts, white plumes where they hit the water |
| Sun dogs | high latitudes, after a squall | uncommon | a halo 22° round a low sun, a bright dog either side at its height (in place of a rainbow: the window always faces the sun, and a rainbow stands opposite it) |
| Waterspout | squall | rare | a funnel lowering from the cloud base, a spray ring at its foot, dissolving |
| Lightning | gale, distant storms at night | common in its weather | a forked bolt to the sea; a flash lights the cloud |
| Green flash | sunset | rare | a second of green at the sun's last sliver |
| Shooting stars | clear night | common at night | streaks, sometimes a fireball with a fading trail |
| Aurora surge | high-latitude night | rare | curtains brightening, rippling and folding over minutes |
| Iceberg calving | high latitude | rare | a slab drops off a berg, a white splash, a slow swell rolling out |
| Seals or penguins on a floe | high latitude | uncommon | figures on drifting ice, one sliding into the water |
| Glowing wake | moonlit night | every night | the wake glows, brighter where a fish darts through |
| Message in a bottle | any calm | very rare | a bottle bobbing past close to the glass, its cork glinting |

**Scheduling** is done on the CPU, from the stop's dice:
- 2–4 sights a stop, filtered by condition and time of day and weighted by rarity.
- No two big sights overlap.
- The first common sight comes within the first minute.
- Rare sights are seeded across the visit, so an hour's idle sees a few.

**Animation** is all on the CPU: each part's pose every frame (the whale's arc, the dolphins'
hops, the birds' glides, the bolt's branches, the spray) from simple curves with a little
noise.

**As built:** the sights are drawn into a layer of their own before the view each frame
(`Lens::render_layered`): every moving part is a quad over the part of the glass it covers,
drawn by its kind's own small pipeline (`fs_sight_*`: scenery, ship, bolt, splash, fish, bird,
streak), and `fs_main` reads the layer once, at the pixel the glass bends its view to, so
drops refract the sights and the mist hides them. The horizon's landmarks moved there too,
with their reflections, which took the skyline out of the view's pipelines. This replaces the
slots-and-masks plan below.

**What the shader gets (the first plan):**
- Up to 8 sight slots in the uniforms: kind, bearing and range on the sea, age, and a few
  parameters each.
- Splash and spray particles share the raindrops' list (64 in all).
- Positions are projected through the ship's roll on the CPU.
- A mask per square of the panel, saying which slots and particles reach it.

**Shapes** are simple silhouettes:
- a capsule chain for a whale's back and flukes;
- curved wings for birds;
- a polygon hull with masts, sails and a smoke plume for ships;
- a tapered tube for a waterspout;
- a jagged polyline for a bolt.

They take their lighting from the condition. Near sights get a cheap reflection: the
silhouette mirrored and broken by the wave normals. Fixed scenery (far icebergs, the island,
the lighthouse tower) goes into the sky bake; only the moving parts are drawn live.

**The HUD's log.** Each sight adds a log line in plain sailor's words with the ship's time
("14:32 Humpback off the port bow"). The last three are listed under the weather lines.

## Integration (where a scene plugs in)

- **New files:** `src/porthole.rs` and `src/shaders/lens/porthole.wgsl`, registered in
  `src/main.rs` (`mod porthole;`).
- **`src/visuals.rs`:**
  - the `Scene` enum gets `Porthole`, in the list near line 126;
  - `size()`, `build()`, and the `SPOTIFY_ROUND_SCENE` name `porthole`;
  - the lens-scene check (`matches!(scene, Scene::Observatory | Scene::Microscope)`, near
    line 1126);
  - the picker thumbnail test (near line 1325), and the `Scene::random` bitmask test
    (near line 1407).
- **`src/diagnostics.rs`:** `diagnose` steps through each condition, then each sight.
- **UI:**
  - `ui/state.slint` scene index comment (around line 322: 5 for the porthole);
  - `ui/screens/idle.slint` (image list and names near line 130);
  - `ui/screens/scene_picker.slint` (a new entry near line 168);
  - `ui/images/scenes/porthole.png` from `visuals::tests::picker_thumbnails`.
- **HUD** titled "AT SEA": position, course and speed, wind (Beaufort), sea state, barometer,
  ship's time, the log.
- **Swipe** moves to the next or previous condition.
- **Bench:** an entry in `lens::tests::frame_time`, which also puts it in the Pi shader check.
- **Previews:** `porthole::tests::previews` to `LENS_PREVIEW_DIR`, with every condition,
  mid-transition, the gale's green water, the heaviest rain, and every sight forced at its
  telling moment, in one contact sheet.
- **Docs:** `docs/porthole.md`, and a row in `docs/benchmarking.md` (benches and previews).

## Targets

- Every pipeline is under budget in `check.sh` with no spills.
- On the software-GPU bench, frames are no slower than the observatory's (~7 ms); the worst
  condition, at its busiest, is under 10 ms.
- The bake fits inside the mist transition, or is spread over frames.

## Steps, each a commit

All twelve are done; the scene as built is described in [porthole.md](porthole.md).

1. **Skeleton:** the edge, the live sky gradient with sun and moon, the 30-minute day clock,
   the sky bake, a flat sea with haze, the roll, the HUD, registration in the app and the
   shader check.
2. **Waves:** the normal-map bake, reflection, glitter and whitecaps; calm dawn and trade
   winds.
3. **Rain on the glass:** drop simulation, tile masks, refraction; the squall.
4. **The gale:** breaking crests, green water, lightning.
5. **Night and fog:** stars, moon glitter, the glowing wake, the lighthouse beam.
6. **High latitude and landfall:** icebergs, the island, the distant ship, the aurora.
7. **The mist transition** between conditions, with the bake hidden in it.
8. **The sight system:** scheduler, slots and masks, the log, forced-sight previews; the
   common sights (gulls, flying fish, passing ships, lightning, shooting stars, the glowing
   wake).
9. **Uncommon sights:** dolphins, whale spout and back, albatross, gannets, sun dogs, seals and
   penguins on a floe.
10. **Rare sights:** breach, waterspout, green flash, aurora surge, iceberg calving, message
    in a bottle.
11. **A performance pass:** every pipeline under budget at its busiest; previews, the
    thumbnail, docs.
12. **Simplify and review.**

## Working notes

- **Tests:** `cargo test --profile fast --bin spotify-round`.
- **Clippy:** `cargo clippy --profile fast --all-targets -- -D warnings`.
- **Formatting:** `cargo fmt`.
- **Shader check:** `SHADERDB_TIMEOUT=900 deploy/v3d-shaderdb/check.sh` (~15 min,
  background; start Docker first). Copy its table to `deploy/v3d-shaderdb/baseline.txt`.
  For a subset: `SHADERDB_TESTS=lens::tests::frame_time deploy/v3d-shaderdb/shaderdb.sh .`
- **Lessons from the observatory and microscope:**
  - Loop over only as many items as exist, never fixed slots with a skip test.
  - Split a pipeline that would hold every kind's code.
  - Bake whatever does not move in a stop.
