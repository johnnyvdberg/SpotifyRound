# The Nautilus: requirements

The Nautilus is one of the idle visualisers: the view from the salon window of Captain Nemo's
submarine on a voyage after *Twenty Thousand Leagues Under the Seas*, drawn as a real 3D scene in
`src/dive3d/` with its shaders in `src/shaders/scene.wesl`. This page says what the scene must do
and look like: first what holds everywhere, then what each of its seventeen seas must contain. How
the frame spends its time is in [pipeline-optimization.md](perf/pipeline-optimization.md).

<p align="center">
  <img src="09-dive3d.png" width="280" alt="The colonnades of Atlantis">
  <img src="10-dive3d-coral.png" width="280" alt="The coral reef under its water ceiling">
  <img src="13-dive3d-city.png" width="280" alt="The drowned city">
</p>

---

## General requirements

### The voyage

- The voyage is a circuit of **seventeen legs of five minutes each**, one sea to a leg. Every visit
  shuffles the order (`voyage::order_for`) from its seed; seed 0 is the canonical reference circuit.
- Every visit gets a **new seabed**: a random heightmap of rolling ground, folded ridges and the odd
  canyon, periodic over 64 units, with rock bedded in ledges and mesas in places and gullies cut
  down every slope (an erosion filter oriented by the slope, each texel worked out alone, so the
  tile stays seamless and is made across the cores). It shelves between the seas, so the boat
  drops into the abyss and climbs out to the ice.
- **The voyage runs through land** (`world::Land`): the valley floor rises and falls along the
  way, a unit and a half either way, into basins and up over saddles; walls stand either side, each
  its own, up to three and a half units high and a quarter to a half of the sea's sight out, ledged
  in places, with spurs reaching in and pinnacles standing alone beside the lane; now and then the
  valley opens out on both sides onto a view. How much of it each sea has is `world::LAND`: most in
  the kelp forest, the wrecks, the vents, the bloom, the glass sponges and the abyss, little or none
  in the meadow, the brine pools, the city, the museum, the ruins and the arctic; the cave, the
  trench and the blue hole keep their own shapes.
- The same seed always gives the same world: a rock stands in the same place every time the boat
  passes it, and `places.rs` can name any moment of any visit.
- A **swipe left** carries the boat on to the next leg, a **swipe right** back to the last, as a
  short fast-forwarded passage, the drifting snow streaking past; a **tap** fades back to the player.
- The course **weaves at every boundary**, so each sea gives way to the next in the middle of a turn
  rather than at an invisible line.
- Each biome keeps its id in every per-biome table (the original eight first, the six newer seas
  after them, the drowned city as biome 13, then the meadow, the glass sponges and the blue hole as
  14 to 16), in Rust and in the shader alike.

### The boat and the window

The boat is sailed as the hull it is: twenty metres long and three high (about 1.8 × 0.27 units),
with the salon window halfway along its port side. `helm.rs` steers it.

- **Pace**: a survey pace of about 1.2 knots, varying only a few percent.
- **It goes where it points.** Its track is the corridor's meander plus a slow wander of the
  helmsman's own and a quicker one, leaning away from the spurs to keep to the valley's floor, and
  it never turns tighter than about three hull lengths.
- **It is not a side-scroller.** In open water the helmsman swings the boat **up to 50° off its
  track** over a couple of minutes, so the window looks well ahead up the boat's way or back down
  it, dipping a little as it looks ahead and lifting as it looks back. Among the ruins of Atlantis,
  whose columns stand beside the lane, it is held nearly straight.
- **It rides the land**: the ground it cruises over settles in a second and a half of the voyage, so
  it rides up over a saddle and down into a basin, and its height over the ground follows a slow
  pattern of its own, skimming low for a minute or two, then riding up to look out over the land
  (where the water shows far enough for the floor to stay in view).
- **Attitude**: it climbs and dives on ballast and planes at up to two metres a second (half as fast
  again blowing its tanks), noses up or down at most seventeen degrees and banks under two and a
  half into a bend. It heels a few degrees to
  port along the trench's rim so the window looks over the edge.
- **Clearance**: every point of the hull, not just the window, keeps about a metre of water under it,
  between it and the tunnel's walls, and under the surface or the ice. It reads the ground and the
  roof several hull lengths ahead, so it starts over a ridge in good time and sails over a gully
  rather than ducking into it.
- **Swell**: near the surface it heaves a few decimetres and rolls a fraction of a degree, less the
  deeper it goes.
- **A swipe's passage** runs the climbs and dives on the voyage's own clock, and the attitude turns
  at most three times its cruising rate.
- The **depth gauge** reads the boat's real depth.

### The salon and its three windows

Each leg is seen from one of three windows (`helm/windows.rs`): the great window in the salon's
port wall, or the round window in either end wall, looking ahead up the boat's way from the bow end
or back down it from the stern end. The end windows look about 17° to port of the way, where each
sea's great sights stand. They look a few degrees down and see a little wider, and the boat rides
half as high again over the ground while the eye is at one, so it sees down the way over the
seabed rather than into the next rise of it.

- **Which window** is the visit's own, a pure function of the seed and the leg. At about half the
  borders a window is drawn (port 40%, bow 30%, stern 30%), and when it is not the one already
  looked out of, the eye crosses the salon: about one border in three.
- **The crossing** takes about forty seconds, centred on the border. The eye draws back from the
  glass as its view widens, crosses the room and turns, and goes up to the other window. It looks
  down a little as it goes, and bows away from the wall it turns to see. Between the end windows
  it turns the long way, past the organ and the library. In a swipe's passage it crosses at its own
  pace, a little over cruising, and catches up.
- **The shutters.** As the eye turns from the glass, the window's iron shutters slide shut: two
  ribbed leaves outside the glass, meeting in its middle. The next window's open as the eye turns
  to it, and the third's stay shut throughout. For the ten seconds or so with all three shut, the
  sea is neither placed nor drawn: no scenery, no seabed, no tunnel. In that time what the sea keeps
  off the glass changes from the first window's way to the second's (`Look::keeping`). It does not
  turn with the eye, so nothing near the track comes or goes in view; the forest's avenue narrows
  for the end windows behind the shutters too.
- **The salon** (`world/salon.rs`), after Captain Nemo's: dark panelling under crimson damask, a
  coffered ceiling, a parquet floor and carpet, and riveted brass portholes in carved surrounds,
  with a frosted lamp either side of each. On the starboard wall, the organ between two cases of
  books. On the port wall, the instruments (manometer, compass, log, clock), a cabinet of shells,
  coral and a crystal, and a velvet divan under two paintings. A table with a globe and a chart, the
  fountain's giant clam, and three globes hanging from the ceiling.
- It rides with the hull, so it is placed each frame, only while the eye is in it, and its textures
  are carried in each part's own space. Inside it the vertex shader gives everything the salon's own
  light: the globes' warmth, and the water's blue from the great window. There is no water haze, and
  no snow or bubbles indoors.
- **Every sea must read from every window.** Looking along the way, what is kept off the glass is
  kept off a circle round it, not off the whole side behind it: the small life on the seabed
  shows ahead, and the forest's trunks stand either side of the way rather than an avenue's width
  off it. `DIVE3D_WINDOWS=bow` (or `stern`, or `port>bow` to cross at every border) sets the windows
  for the previews.

### What the window must never show

- **Nothing pops in.** Things that come and go fade: encounters fade over the rim of the glass as
  they swim into view, a sea's scenery fades by coverage as its biome comes and goes, the ice fades
  at its edges, and placers fade at the edge of their range. What lies beyond the sea's sight is
  not drawn: the haze has made it the open water's colour exactly before it goes. The static scenery cache is rebuilt
  once the window has moved 0.2 units or turned 0.04 rad, and placed for a view widened by that
  much, so nothing is missing at the rim or at a placer's depth cut-off in between.
- **No hard switches of detail.** A model is drawn coarser only where the difference from the full
  model, in shape, colour and shading, is below what the window can show at that distance and in
  that sea's haze. Far coral becomes a cut-out card only where its branches no longer read, and the
  card dissolves as the model takes over.
- **No seams.** The seabed's tiles meet without cracks across their levels of detail, and every
  biome's shape agrees between Rust (`world::biome_shape`) and the shader.
- **No bubble on the glass.** Bubbles keep at least 1.2 units from the window and fade before they
  reach it.
- **Nothing in the corners.** The panel is round; the corners of the square the sea is drawn into
  are masked off before anything is drawn, and nothing outside the round window is drawn at all.

### On the seabed

What lies on the bottom is bedded into it, by rules kept as data (`world::bed`, applied by
`world::seat`), not placed on it:

- Each kind of thing has a **bed**: how much of it is sunk, whether it leans with the slope (stones,
  starfish, hulls, fallen drums) or stands plumb (stalks, sponges, columns, temples), the steepest
  ground it is found on, and how far the ground may fall away under it. Nothing hangs over a lip or
  straddles a hollow; what would is left out (a wreck tries a few berths near its cell first).
- The **sand line** on a grounded model follows the slope under it, and **silt drifts** up the side
  that faces the bottom current (`CURRENT` in `scene.wesl`), more against a big thing than a small one.
- The sand's colour (and the sand's light) is taken up a grounded model's foot over a band of a few
  centimetres. For a thin thing (a plank, a crust, a mat) the band is no more than a third of its
  own height, or the sand would colour all of it. The height comes from the model's real box (taken
  as the library is built) turned as the instance is. It is worked out once per instance where
  its ground is found (`world::bedding`) and packed over the flag that marks it grounded, so the
  shader does no more than it did.
- How **stony** each sea's bottom is and how many of its boulders are **bedrock outcrops** (long,
  tilted with their strata, scree below them down the slope) are per-sea tables (`world::STONES`,
  `world::OUTCROPS`): stony in the abyss, the trench and the vents, few stones on the Sargasso's
  silt, the bloom's ooze and the brine's crust, almost none on the reef, no outcrops through
  Atlantis' paving.
- **Wrecks** lie settled to the bilge along the slope, with scour pits dark with shell and gravel at
  bow and stern and planks, guns and ballast strewn down-current; **ruins** have their fallen drums
  rolled to rest with chips of their fall, and rubble before each temple front.
- The **rock that rises beside the way is lived on** (`world::rock_life`, `world::ROCK_LIFE`, the
  `ROCK_LIFE` element): wherever the floor stands above the floor at the lane, on the land's walls,
  ledges and pinnacles, the trench's rim and the hills, and a third as much on the level floor near
  the lane, each sea grows its own: stars and pale anemones in the shallows, urchins in the kelp,
  plumose anemones and orange whips on the wreck rock, fans and amphorae on Atlantis' hills,
  glowing crystals up the cave's walls, red whips and glass sponges in the abyss, tables and brains
  crowning the reef's pinnacles, weed and fans in the Sargasso, tube-worm thickets at the vents,
  mussels round the brine, lit violet whips in the bloom, weed reclaiming the city's slopes, fans
  round the blue hole, stars and urchins round the museum. Each kind is held to the rock by its
  [`bed`](../src/dive3d/world.rs) row (growth upright, stars, shells and urchins along the slope,
  nothing on a sheer face or a lip), seated by its own model's height; the cave's crystals are
  glass. It keeps clear of the boat's lane by its own size and, in the seas the divers walk, of
  their whole walk (`DIVER_LANE` and their stray), so they never have to step round it; nothing
  grows under the museum's halls. The swaying kinds sway.

### Water, light and sky

- The **ceiling of every shallow sea is water**: the underside of the surface seen from below, a
  backdrop rather than a second scene. Outside the critical angle the surface is a **mirror** of the
  dim water under it; swells and two short chops across them tilt it into **moving facets**, and
  the faces turned toward the window within 48.6° of their normal show the sky through them
  (**Snell's window**), brightest at its rim, as flashes out of the mirror; the caustic web is the
  light the waves focus under it. Washed toward the open water and dissolved into the haze at the
  sea's sight, so it stays low in contrast.
- The **sky shows only where a ray can leave the water**: inside Snell's window overhead and through
  the leads in the polar ice. The cave, the vents, the bloom, the drowned city, the glass sponges and
  the abyss have no
  sky at all.
- **Daylight loses its red first** on the way down, so the deeper the boat, the bluer the light.
- Each sea has its **own water**: its colour, its haze with distance and how much sun reaches it.
- Each sea has its own **sight** (`world::SIGHT`, one unit is about eleven metres): the haze
  reaches the water's full colour exactly there, and **nothing beyond it is drawn** (placement,
  models, seabed tiles, impostors). Real water limits sight to tens of metres, less in murky seas:

  | sea | sight | | sea | sight |
  |---|---:|---|---|---:|
  | blue hole | 16 | | wrecks | 9 |
  | polar ice, trench, sargasso | 13 | | glass sponges | 8.5 |
  | Atlantis | 13 | | forest, cave | 8 |
  | coral reef | 12 | | abyss | 7 |
  | drowned city, meadow | 11 | | brine flats | 6.5 |
  | shallows | 10 | | vents | 6 |
  | | | | bloom | 5.5 |

  The haze is `1 - exp(-2.4 d / sight)` scaled to reach one at the sight, so half of a thing is
  hidden at about a quarter of the sight. Looking up the haze's way is up to 0.6 shorter (a shape
  against the bright surface shows further than one against the dark water level with the window),
  and light carries twice as far as shapes: the drowned city's lit windows, sun shafts and the
  vents' plumes show out to twice the sight. The haze also sets how coarse a distant model may be.
- **Sun shafts** slant down where the sea is shallow and bright enough, rooted in a grid fixed in the
  world so the boat sails among them, breathing and swaying with the waves above.
- **Light sources**: the sun through the surface, the searchlight as a real spotlight turning with
  the boat, and up to eight point lights nearest what the window looks at (lava, vents, the volcano,
  lamps, lures).

### Life and encounters

- **Schools** are patchy, mostly small and now and then a great cloud, each fish beating its tail in
  step with its speed.
- Every couple of minutes a **sister of the Nautilus** may cross the window, passing the other way,
  overtaking, keeping pace alongside, far off across the water or nosing out of the gloom. She is
  steered as a heavy hull, kept clear of the scenery, and in dark seas her searchlight sweeps ahead.
- Animals move in the **vertex shader** from the clock and their own phase: tails sweep, flukes and
  wings beat, kelp and fans sway, bells pulse and tentacles trail.

### Performance on the Raspberry Pi 5

- The sea is the panel's **1080 × 1080 with one sample**; there is no smaller profile.
- **Every place must fit the 16.7 ms frame of a 60 Hz panel**, with room for the rest of the app:
  the kiosk has about 2 ms of its own, so a place should measure **at most about 14 ms** in the
  `hotspots` benchmark.
- On the Pi's VideoCore VII, fragment cost follows **instruction count and register pressure**. A
  shader too large for its registers runs at fewer threads for every pixel it draws, so a feature
  costs its registers even where a branch skips it: what does not show is removed, not gated.
  Work is baked into vertices or textures where it can be, and each material has its own pipeline
  so no other model pays for it; so do the water's skies and the coral cards' forms. Every shader
  that covers much of a reef view (the water, the seabed, the plain models and every coral card)
  runs at the full **four threads**.
- The CPU builds the scene in about a millisecond a frame on the Pi; the static scenery is cached.

---

## Per scene

### Shallows

- Sunlit **kelp** swaying over pale sand and rocks; sea fans and clams in the gardens.
- A **right whale** near the surface, **dolphins**, **manta rays** and **green turtles**, and schools.
- Bright water with **sun shafts** and **Snell's window** overhead.

### Coral reef

- A **shallow tropical reef**: flat-topped bommies and the ridges joining them, with winding sand
  gutters between, and coral covering about two thirds of the ground.
- Colonies laid out in **stands of one species** (staghorn thickets, table terraces, brain boulders,
  bush, finger and soft corals), with the odd stray of another kind; bigger on the bommies' tops.
- **Table corals** in Acropora's browns, olives and creams whatever the colony's cast.
- **Muted, living colours** (ochre, brown, mauve, olive, cream), as under a few metres of water, not
  the saturated colours of a lit photograph, and the same hazy blue water as the other seas.
- **Reef fish** hovering in swarms over the colonies, as one-quad impostors in the static cache;
  turtles and mantas along the reef.
- Colonies are models within 3.2 units and cards out to 8; beyond 4.5 units a thicket or a terrace
  is only its biggest heads.
- The far staghorn's cards are baked silhouettes (`textures::Surface::Staghorn`), four colonies
  that stay whole inside their card, not traced limb by limb.
- *Open*: the bommies are still smooth hills rather than lumpy coral heads.

### Forest of Crespo

- The **submarine forest**: tall algae branching like trees, each tree one model (trunk, boughs,
  clustered crown) at three levels of detail.
- Kelp, sea fans and clams among them; **turtles** rowing through.
- A **party of divers** in Rouquayrol-Denayrouze suits walking the seabed, the leader carrying a
  Ruhmkorff lamp, on paths that bend round the trees.
- **Sun shafts** falling between the trees.

### Seagrass meadow

- A **sunlit shelf of seagrass**, shallow and green-lit: beds of strap blades swaying, standing a
  little proud where their roots hold the sand, cut by shallow tidal channels, with **bare white
  blowouts** between where cushion stars and conchs lie.
- To port the shelf shoals toward a **mangrove shore**: the prop roots of red mangroves arch down out
  of the surface to the floor, crusted with oysters and sponges where they stand in the water.
- **Turtles** grazing, rays on the sand, fry and silversides; sun shafts. Green, clear water.

### Sargasso

- **Golden-brown weed rafts** floating overhead as the sea's ceiling, with jacks under them, a pod
  of **mahi-mahi** hunting there and turtles keeping to the weed.
- The open ocean's **deep, clear blue**, among the clearest water there is; gold light coming down
  through the weed over olive silt.

### Trench

- The boat sails along the **rim**, with the gulf beside the window: gullies cut across the rim, the
  near wall steps down in terraces to a floor some sixty metres below, and the far wall climbs back
  in terraces above the rim.
- All of it is the **seabed's own height** (`world::trench_profile`, mirrored in the shader), so no
  pixel pays for the walls.
- Slabs of rock jutting over the near drops, **sediment** spilling from every lip; sponges, sea fans and
  tube worms on the far wall; faintly glowing **sea pens** and crinoids on the terraces; **lights
  blinking** in the dark at the bottom.
- Clear water, so sunlight slants down into it. The boat **heels to port** to look over the edge.

### Wrecks (Vigo Bay)

- The **galleons of Vigo Bay**, half buried, their **treasure spilling out**.
- **Sharks**, mantas, grunts and fry gathered round the hulls, a few drifting jellyfish; sun shafts
  over the wrecks.

### Hydrothermal vents

- **Black smokers** with tube worms round their feet, smoking into nearly black water.
- Almost no sun; the vents' own glow is the light.

### Atlantis

- **Colonnades along avenues**, many columns broken with their drums fallen beside them, and
  **temple fronts** farther off, on a nearly flat paved seabed.
- The **volcano** whose fire lights the drowned city.
- The **divers** walk here too; mantas among the ruins.
- The boat is **held nearly straight**: the columns stand close beside the lane.

### Drowned city

- A Milliard City sunk off its propeller island: **towers of brass and iron**, square and stepped
  behind cornices, round under glass cupolas, a stepped hall, an arcade, works and a picture palace,
  in blocks either side of a **clear avenue** the boat follows and on into the haze, where only their
  lit windows show.
- **Glass domes** over halls, lit **walkways** strung between towers, **great pipes** and valves
  along the avenue, **neon** roundels on the facades, **searchlights** sweeping from the crowns, kelp,
  barnacles and bubbles at their feet.
- **Lit windows** on a grid, some flickering, with a **lift** riding up some faces. Behind each lit
  pane is a **room painted flat**: a lamp to one side lighting the ceiling, darker floor and corners,
  its own wallpaper, and in some curtains, a blind, or someone pacing. From the street a room's depth
  does not read, so it is not modelled.
- Glass and polished brass **mirror one water tone**, stronger at grazing angles; building feet are
  silted and shadowed; warm **pools of light** lie on the seabed under the lit windows.
- Teal-green, clear water; no sky. The city's lights are one material (`city_light`), within the
  Pi's register budget.

### Brine flats

- **Salt spires** built up by seeping brine, crusted lumps and broad, shallow **salt terraces**.
- Dark, still **brine pools** lying in hollows of the crust, a surface of their own catching the
  light, a pale shore of bacterial mat round each and seep mussels ringing that; the odd **brine
  shrimp** glinting over them.
- Pale, milky water over a pale, almost neutral crust.

### Lava cave

- A **massif** rises across the corridor; the boat enters through a **mouth in its cliff face** and
  leaves by the far one.
- The **tunnel runs nearly the whole leg**: a ragged arch of basalt veined with molten rock, hung
  with stalactites, with **three halls** joined by **narrows**:
  - the **forge**: a lava fall down the far wall into a glowing river along its foot;
  - the **grotto**: breathing luminous colonies and a still pool;
  - the **colonnade**: a shaft of pale light from the vault.
- Off the tunnel open the cave's **five secrets**, the same in every cave in an order of the seabed's
  own: a passage down to a chamber of molten rock with embers drifting out, a grotto of luminous
  creatures, a gallery of violet crystals, a doorway of dressed stone with signs on its lintel and
  steps up into a warm light, and a chimney letting down a shaft of light. Each bends round a corner,
  so its end is never seen.
- **Nooks** in the walls: a landing party's camp, a crystal pocket and a still lava pool, with
  stalagmites, rubble and flowstone between them.
- At dead slow the helmsman sets the boat **up to 60° across the tunnel** so the window looks up it
  and into each hall, never farther than the hull clears both walls.
- No sky. The rock's lighting is **baked into the tunnel's vertices**, and the tunnel has a material
  and pipeline of its own.

### Bloom

- A **dense drift of jellyfish**, the moon jelly the bloom's own, over a soft blue-grey ooze.
- **Glass sponges**, violet fans and glowing **sea pens** on the floor.
- Deep indigo water; no sky.
- Jellyfish are the most detailed animals: a scalloped, canalled bell with an inner shell and a warm
  stomach, frilled oral arms and a fringe of trailing tentacles, in five species, lit as separate
  materials in the additive glass pass.

### Glass-sponge reef

- Cold, deep and dark before the abyss: **mounds of silt crowned with glass sponges**, pale lattice
  tubes flaring at the rim, spiralling ribs and hoops open so the water shows through, faintly lit
  as if ghosts of themselves; the dead ones grey, short and fallen on the mounds' flanks, their
  skeletons broken into the silt as pale spicule mats.
- **Rockfish** hanging still over them, crabs and squat lobsters, siphonophores drifting by.
- Deep blue water, dim but never black, so the lattices stand in silhouette against it; little
  sun and no sky. The boat keeps low over the mounds, and the reef runs between them as well,
  thinner, never empty silt.

### Blue hole

- A **vertical sinkhole** in a shallow white bank: the bank bright and turquoise under a clear sky,
  grown with the reef's coral more thinly up to the lip of the drop,
  then an elliptic shaft the boat sinks into and climbs out of, its wall (`Model::HoleWall`)
  **banded with limestone strata**, darker down the shaft, broken by two overhanging **ledges with
  stalactites** under them from when it was a dry cave.
- A **halocline** across the shaft a little under the first ledge, shimmering like a second surface
  as the boat passes through it.
- The bank lies shallow (1.9 units), bright under the sun; down the shaft the water deepens to
  **ultramarine**, never a grey murk, so the walls stay in view until near the floor.
- The clearest water of the voyage, turquoise over the bank and an ever deeper ultramarine down the
  shaft; sun shafts falling into it; mantas, turtles and sharks over the bank.

### Abyss

- A **steep drop** into rugged, deep ground, in nearly lightless water.
- The **giant squid**, the poulpe of chapter XVIII.
- Helmet and crystal jellies and comb jellies; black smokers.
- The sister submarine is little more than her lights.

### Polar ice

- The **underside of the pack ice**, with keels of broken ice hanging from it and its edges fading.
- The pack is **floes** of different thickness, rounded where they ground together, with bright
  refrozen seams between them; its texture has melt scallops and frost.
- The **keels** are pressure ridges of rubble worn round, rounded lobes of different depths under a
  ragged outline, several levels of detail (`mesh::keel`); now and then a deeper, broader one off the
  lane. They are **lit through**: pale blue-white where the ice is thin, a deeper glacial blue down
  their thick middles, brightest at their silhouettes, in the sheet's own pipeline and haze.
- **Leads** in the ice opening on to the real sky, where the **aurora** shows; the sky is a baked
  cubemap.
- **Penguins** flying past and **narwhals**; sponges and starfish on the polar floor.

---

## How the requirements are checked

| What | How |
| --- | --- |
| Every model alone, for looking each over | `DIVE3D_MODELS=models.png cargo test --release dive3d::tests::models_sheet -- --ignored` (`DIVE3D_MODELS_ONLY=18,21` for a few, larger; the museum's exhibits on its leg) |
| Every sea, moment and effect | `DIVE3D_SHEET=docs/dive3d-scenes.png cargo test --release dive3d::tests::scenes_sheet -- --ignored`, with the labelled [index](dive3d-scenes.html) |
| Before/after pictures of every place | `deploy/shots.sh run before`, change, `deploy/shots.sh run after`, `deploy/shots.sh compare before after` (below) |
| Full-size shots of every place | `DIVE3D_SHOTS_DIR=<dir> cargo test --release dive3d::tests::screenshots -- --ignored`; `DIVE3D_SHOTS=cave` keeps the places whose names contain `cave`, `DIVE3D_SHOTS_SEED=<visit>` shoots another circuit |
| The hull's motion and clearances | `dive3d::helm::survey::the_hull_moves_like_a_heavy_boat`; `HELM_LOG_DIR=<dir> cargo test --release survey -- --ignored` logs the voyages |
| The voyage climbs, turns and runs between walls | `dive3d::helm::tests::the_voyage_climbs_turns_and_runs_between_walls` |
| No pop-in from the scenery cache | `dive3d::world::tests::the_static_cache_never_lags_the_window` |
| Biome shapes wrap with the heightmap | `dive3d::world::tests::the_biome_shapes_wrap`, `dive3d::heightmap::tests::the_seabed_has_relief_and_wraps` |
| No bubble on the glass | kept by the sprite shader (`vs_sprite`); `bubble_constants_match_the_shader`, `bubbles_never_pop` |
| Sister submarines move like hulls | `dive3d::world::tests::submarines` |
| Frame time per place on the Pi | `hotspots` (below) |
| What each part and effect costs | `PI=<user>@<pi> deploy/bench-pi.sh features TAG`; the table is `docs/perf/feature-costs.md` |

**Seeing what a change did.** `deploy/shots.sh` renders every place of `dive3d::places::all()`
(the legs of the voyage, each at three moments, another visit's seabed, the cave's tunnel, the
swipe passages and the submarine encounters; fixed seeds and times, so two runs of one build are
byte-identical) and compares two runs:

```sh
deploy/shots.sh run before                    # target/shots/before/index.html: a contact sheet per sea
# ...change, rebuild...
deploy/shots.sh run after DIVE3D_SKIP_EFFECTS=1   # NAME=VALUE pairs go to the test (DIVE3D_SHOTS=cave, ...)
deploy/shots.sh compare before after          # target/shots/compare-before-after.html, and the table
PI=<user>@<pi> deploy/shots.sh pi after-gl    # the same on the Pi (test binary, kiosk frozen): driver differences
```

The comparison page lists the places most-changed first, each as before | after | difference
times 16, with the share of pixels that moved by more than 2/255 and the mean and largest change, and
a per-sea summary on top; identical places are folded away. Places are matched by name, and the
names carry the sea, so a reordered voyage shows as places added and removed rather than as changes.
A new leg is picked up with no change to the tool. `deploy/shots.py` holds the page generation. An
unchanged render scores exactly 0, so anything on the page is a real difference. `previews` and
`scenes_sheet` remain for the 28-frame legs overview and the labelled sheet.

**Measuring on the Pi.** Build the test binary on the Mac with `deploy/build-for-pi.sh --tests`
(touch `src` first when switching between trees, since builds share one cargo target volume), then
let `deploy/bench-pi.sh` copy it over, check the Pi's copy by checksum, freeze the kiosk while
`hotspots` runs and bring the table home:

```sh
PI=<user>@<pi> deploy/bench-pi.sh run before DIVE3D_HOTSPOT_SCENES=coral,shallows
# ...change, rebuild...
PI=<user>@<pi> deploy/bench-pi.sh run after DIVE3D_HOTSPOT_SCENES=coral,shallows
deploy/bench-pi.sh compare before after   # place by place, median, worst, places over 14 ms
```

`hotspots` times every leg of each visit at three places in it (`DIVE3D_HOTSPOT_PLACES`, default
`0.15,0.45,0.85`). `DIVE3D_HOTSPOT_SCENES=coral,city` limits it to some seas, and `DIVE3D_SKIP`
(pass-level parts) and `DIVE3D_SKIP_EFFECTS` (model groups and sprite kinds, see `dive3d::part` and
`dive3d::effect`) leave parts out, to price them without a rebuild. `effect_cost` prices every
switch at once over all legs, `frame_time` averages each leg, and `cpu_cost` the CPU side.
`spotify-round-tests gpu_cost::videocore_vii --ignored` confirms the adapter really is the Pi 5's
V3D before a measurement is trusted.

**What the GPU's units did.** `hotspots` prints each place's `bin_ms` and `render_ms`, the V3D's
binning engine (the vertex shaders' binning pass and the tiling) and its render engine (the vertex
shaders again and every fragment), from `gpu_stats`: whether a slow place is geometry or pixels.
`DIVE3D_COUNTERS=name,name,…` adds the V3D's own hardware counters a frame (up to 32 of the 93;
`spotify-round-tests v3d_perf --ignored --nocapture` lists them), counted by a global kernel perfmon
round the unmodified benchmark (`src/v3d_perf.rs`), so one run says what a skip sweep needed eight
for: shader instructions and stalls by cause (texture, tile buffer, vertex memory, SFU), quads that
reach the depth test against those that pass it, triangles binned, texture and memory traffic.
Compare two builds' counters rather than reading one alone: the units of the cycle counters are
undocumented. The V3D here has 4 slices of 4 QPUs.

**Shader registers without the Pi.** `deploy/v3d-shaderdb/shaderdb.sh <checkout>` compiles every
pipeline with the Pi's own Mesa (v3dv, V3D 7.1) on the Mac and prints, per shader, its instructions,
**threads**, temporaries and spills. It matched the Pi's own `V3D_DEBUG=shaderdb` exactly, so a
shader can be brought back to four threads before any Pi measurement; the Pi then confirms the
milliseconds.

**Half precision does not pay here (Mesa 26.2).** V3D 7.1 has native f16 add, multiply, min and
max, but Mesa keeps each f16 in a whole 32-bit register and never pairs two into its packed
`vfmul`/`vfadd`; everything else (dot, exp, mix, comparisons, texture results) is widened back to
32 bits. Tried on 2026-10-31 with shaderdb: `light_at` in f16 cut the model vertex shaders by about
1% and made the glass spill; the city's lighting in f16 added instructions and uniforms and saved 2
of its 51 temporaries, nowhere near four threads. No shader gained a thread. Worth retrying only if
Mesa learns to vectorise 16-bit ALU work.

On 2026-10-31 (`hotspots`, four visits, 168 places): median **10.3 ms**, no place over 14 ms, the
worst 13.7 ms (an arctic view); the reef's worst is 13.1 ms (coral) and 12.3 ms (shallows).

![Every Nautilus scene and effect](dive3d-scenes.png)
