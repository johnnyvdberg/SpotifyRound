# Plan: weather that moves, and a voyage from land to land

What comes next for the porthole ([porthole.md](porthole.md) describes it as it is): hidden pixels left
undrawn, eleven kinds of weather, and landscapes the ship leaves, loses sight of and raises again with
open sea between. Nothing here is built yet. Figures called *measured* are from the Pi on 2027-01-02, at
`e60478f`; the rest are aims.

## Rules for all of it

1. **12 ms.** No view takes longer on the Pi (`BUDGET`), settled or changing, with the sights that can
   come in it. A part that does not fit is made cheaper or left out; the budget does not move.
2. **Small pipelines, no branching.** What a view does not show is not in its shader. A new thing is, in
   this order of preference:
   1. part of a strip worked out ahead (the heavens, the clouds, the coast), which a frame only reads;
   2. quads of their own, over just the pixels they cover, with a pipeline of their own;
   3. a pipeline constant (`override`) in a shader of the frame. Only when neither of the others can do it.

   Never an `if` on a uniform to choose between looks. Numbers that only scale or move something are fine.
3. **Worked out once, then read.** What does not change is baked and read from memory (next section).
4. **Four threads.** A shader drawn every frame stays within 32 registers; the shader check fails
   otherwise.
5. **Nothing pops.** All of it comes and goes through the changes there are (`TURN`, `come`, `sea_come`).
6. **Few more pipelines.** Each one costs start-up: 26.7 s without the shader cache and 5.8 s with it
   (measured before the sunrises). Aim: under 30 s and 6.5 s with all of this in. So no new flag that
   multiplies `fs_sea` (129 pipelines now) or `fs_sky` (67).

### Where the room is

| Slowest views now (measured) | ms |
| --- | --- |
| Hurricane, wet glass, mist | 11.9 |
| Sunset landfall, dusk, moon and stars, changing | 11.5 |
| Gale with the lighthouse | 11.3 |
| Thunderstorm at night, wet glass, lightning, changing | 11.0 |
| Calm dawn, mountains on the horizon | 11.0 |
| Sunrises and sunsets, the sun on the horizon | 11.0 |

So hail, pack ice, gusts and a second coast have to be paid for: part 1 and part 2 come first. The single
frame at a change of weather is watched too: one took 16.7 ms, against 14.6 before the sunrises. Aim:
none over 15.

## Part 1. Worked out once, read from memory

Already so: the wave tile, the moon, the mist's billows, the rock, the Milky Way (kept on disk), the land's
heights, the clouds' shapes. The coasts are not: each is worked out again and again from noise, in shaders
of 437 to 1,237 instructions, though only its light changes.

| | Static: baked once | Changes: worked out as it is read |
| --- | --- | --- |
| **Coasts** | colour, slope, distance, how sheltered each point is, which are windows or snow | sun, moon and sky light, haze, lit windows, what blinks or turns |
| **Clouds** | shape, thickness, own shade (as now) | light, colour, drift (as now) |
| **Showers** | a curtain of rain: streaks, ragged foot | place, slant, strength, light |
| **Gusts** | a repeating map of ruffled water | where they run, how dark |
| **Frost** | one tile: how soon each point freezes, and its crystals' slope | how far it has grown, light |
| **Pack ice** | a repeating tile of floes: edges, height, order in which they close | how closed it is, light, swell |
| **Steam, fog banks** | the mist's billows there are | place, strength, light |

**The coasts' new way.** Baking a coast gives two textures: colour with a mask (windows, snow, water), and
slope, distance and shelter. One small shader lights any coast from them (`fs_coast_light`, aim: under 150
instructions, four threads), in the heavens' slices as now. Moving parts (windmills, wind turbines, a
harbour's lamps) become quads of their own. The 17 coast shaders stay, as the bakes, run a few columns a
frame during the open sea before the landfall.

**Memory and formats.** All of today's baked textures are 64 bits a texel. New ones are 32 at most
(`Rgba8Unorm`, `Rg8Unorm`, `R8Unorm`); one existing one, the clouds, is tried at 32 to see whether it is
faster or bands. Aim: no more than 32 MB added in all.

**Kept on disk** if it takes longer than a frame or two and is the same each voyage (frost, floes, gusts,
showers' curtains), as the Milky Way is: named for the shader that made it. Coasts depend on the voyage's
dice and are baked on the way.

**Done when** a baked and lit coast cannot be told from today's in the `every_coast` pictures, by day, at
sunset and at night, and two coasts at once cost a frame no more than one does now.

## Part 2. The depth test

The GPU can throw away pixels behind something nearer before they are shaded, and the Pi's driver now does
it early, in the rasteriser. The Nautilus gained about 0.8 ms from that. The porthole has no depth buffer.

**What it cannot gain.** The sea and the sky are already cut along the horizon, the sea's strips do not
overlap, and nothing is drawn behind solid mist or the corners. Glows, rain, mist and glass are see-through
and hide nothing.

**What it may gain**, likeliest first:
1. The sky behind the hurricane's great seas: the sky is drawn first, then hills of water over it, in the
   slowest view there is. And those hills over one another.
2. The sky behind a coast, an iceberg or a ship, and the sea behind a hull.
3. Pack ice over the sea.

**Step 1: measure.** Count what is drawn and then covered, for the ten slowest views and every coast, by
adding up solid pixels; price it with what the sky's pixels cost. **Go on only if it saves 0.3 ms or more in
one of the slowest views.** Otherwise write the figures here and stop.

**Measured, 2027-01-02** (`e60478f`, with the sky, the waves or the sights left out in turn, and pictures
that count what covers what; the benchmark's own voyage):

| View | ms | sky drawn, of the glass | of it covered | waves drawn twice or more | may save, ms |
| --- | --- | --- | --- | --- | --- |
| Hurricane, wet glass, green water | 11.6 | 62 % | 2 % | 11.5 % | 0.8 |
| Hurricane, wet glass, green water, changing | 11.3 | 67 % | 2 % | 12.4 % | 0.9 |
| Hurricane, lightning, changing | 10.2 | 72 % | 22 % | 2.8 % | 0.7 |
| High latitudes, mountains | 8.9 | 60 % | 8 % | | 0.25 |
| High latitudes, the ice tower | 9.9 | 63 % | 7 % | | 0.2 |
| Every other coast, ships, the lighthouse | 7.7 to 11.0 | 58 to 65 % | 0 to 4 % | | 0.15 at most |

So step 2 pays and step 3 does not: **coasts and hulls are left as they are.** The same run found a sunset
at 12.5 ms that the timing test did not have: reading the sights' layer over the whole sky, which the stars
made as high as the glass, cost it 1 ms. The stars are laid over the sky as quads instead, and the test
times both voyages.

**Step 2: the great seas.** A 16-bit depth buffer in the view's pass, cleared at its start and never stored
(`StoreOp::Discard`), so it stays in the GPU's tile memory. The swell is drawn first, writing depth, then
the sky behind it.

**Step 3: solid sights.** Coasts and hulls are drawn into the sights' layer, which the view reads through
the bevel. Their solid inside, a little smaller than they look, would be drawn in the view first, bent as
the bevel bends it, to hold the sky back. Soft edges stay in the layer. The layer itself stays: the
raindrops read it.

**Keeps it fast:** one direction of comparison in the whole pass, never `Always` with depth writes, no
`discard` in what writes depth. Pictures must come out the same, byte for byte, but for a pixel along
edges, which are looked at.

## Part 3. From landscape to landscape

Now a coast is dealt to a stop by itself, at about one in three, and swings in and out within 12 s either
side of the change. Instead the voyage has **legs**:

| | Stops | What one sees |
| --- | --- | --- |
| **Along the coast** | 1 or 2 | the land abeam, sliding by, its near parts faster than its far ones |
| **Leaving** | 1 | it draws astern and shrinks, pales into the haze, and its foot sinks first under the horizon |
| **Open sea** | 2 to 4 | no land at all; seabirds thin out; whales, ships and weather have it to themselves |
| **Landfall** | 1 | a cloud standing over something, gulls, then the highest peaks over the line, then the rest |
| **Along the next** | 1 or 2 | another kind of land |

- **The route** is a pure function of the seed (`leg_of(seed, stop)`), so the barometer can look ahead and a
  stop can be jumped to. Neighbours suit each other: fjords, glaciers and snow peaks north; palms, desert,
  limestone and mesas south; cliffs, castles and ports between. It moves by the climate, never from ice to
  palms in one leg. The seasons shift it.
- **Distance drives it all.** One number, how far off the land is, gives its size, its haze and how much of
  its foot the earth's curve hides. It follows a smooth curve over the whole leg, not the 12 s of a change,
  so weather changes while land stays in sight.
- **Near and far.** The bake keeps two layers, the shore and what is behind, which slide at their own
  speeds: depth for the price of one more read.
- **Two coasts at once** only when one leaves as the other rises, both far off and small. Each has half the
  rows then.
- **Weather and land** are dealt apart. Thick weather hides the land, and it is there again as it clears.
  Ice keeps to cold legs; dust (10) to the desert.
- **Fixed landscapes** in the scene creator and the settings' *coastlines: often* stay as they are.
- **Pipelines:** none new in the frame. The coast's quad gets its size and sunk foot from the vertex shader.

**Done when** a test sails 40 legs and finds open sea between every two lands, no jump in size or place from
frame to frame, no ice next to palms; and pictures of a whole leg, every 10 s, look right.

## Part 4. The weather

*Where* says what pays for it: **ahead** (a slice a frame, next to nothing), **quads** (only the pixels
they cover) or **sea** (the sea's own shader).

| | | Where | Baked | Frame cost, aim |
| --- | --- | --- | --- | --- |
| 1 | Passing showers | ahead; quads over the ship | curtain | 0.1 ms; over the ship as a squall's rain |
| 2 | Wind one can see | quads | gusts | 0.4 ms |
| 3 | Fronts | ahead | the shelf cloud's strip | 0 |
| 4 | Overcast with drizzle | ahead; rain's quads | a strip | under 9 ms in all |
| 5 | Hail and sleet | quads | none | 0.3 ms, in place of rain |
| 6 | Frost; pack ice | quads; sea | frost, floes | 0.3 ms; as the sea it replaces |
| 7 | Low fog, sea smoke | ahead; half-size quads | the mist's | 0.5 ms |
| 8 | The hurricane's eye | ahead | the eyewall's strip | under the hurricane |
| 9 | Moon halos and moonbows | half-size quads there are | none | as the sun's |
| 10 | Dust haze | ahead | none | 0 |
| 11 | St Elmo's fire | quads | none | 0.1 ms |

1. **Passing showers.** One to three cells under distant cumulus, each a grey curtain slanting down the
   wind, darker at the cloud, torn at the foot, with the sea dulled under it. They drift along the horizon;
   about one in four comes over the ship: the light goes, rain for 20 to 40 s, drops on the glass, then sun
   and now and then the rainbow. In trade winds, doldrums, fair landfalls, thunderheads. A heaven with
   `SHOWERS` has them; others do not know of them.
2. **Wind one can see.** Dark patches of ruffled water run down the wind towards the ship, laid over the sea
   by multiplying, as 20 to 40 flat quads, so the sea's shaders stay as they are. Swell, whitecaps and the
   ship's roll rise and ease by a slow curve within a stop (one force up or down); those are numbers the
   sea already takes, so free. A gust that arrives flicks the spray and slants the rain.
3. **Fronts.** Weather comes in an order that makes sense: high wisps, a veil and a halo, grey, rain, a
   sharp clearing with showers behind it. About one such system a day, dealt by the seed; other stops as
   now. Ahead of a thunderstorm a **shelf cloud**, a low dark roll from side to side, comes up from the
   horizon and passes over as the gust hits. It uses the change of weather there is: the shelf is its edge.
4. **Overcast with drizzle.** A new weather, in any season and at any hour: an even grey layer with faint
   folds, a dull sea without glitter, a few fine drops, horizon soft. Common, so that the grand ones stand out. At
   dusk it has the faintest colour low down.
5. **Hail and sleet.** In thunderstorms, a burst of 10 to 20 s: white stones streaking past, bouncing off
   the ledge, a few ticking on the glass. The vertex shader works out each one's path and bounce from the
   clock. While it hails there are fewer streaks of rain. Sleet is rain's and snow's quads together, half
   of each, between a rainy stop and a snowy one.
6. **Frost and pack ice.** Frost creeps in from the rim in the cold, feathers of it, and shrinks in the sun:
   a ring of quads, none in the middle. Pack ice is a weather of the high latitudes' winter: loose floes,
   then closed to dark leads, lifting on the swell. Its sea has its own shader in place of the
   waves' chop and foam, not in addition.
7. **Low fog and sea smoke.** A bank lies on the sea with blue sky over it, mastheads and hilltops standing
   out; the ship runs through it. On freezing mornings steam rises off the water in wisps that lean with the
   wind and turn gold at sunrise. At most half-size quads, near the horizon.
8. **The hurricane's eye.** Hurricane, eye, hurricane: three stops together, now and then. The rain stops,
   the sky opens to blue or stars with a curved white wall of cloud all round, seabirds circle, the seas
   still run high but from all sides; then the wall comes on.
9. **Moon halos and moonbows.** The sun's halo and the rainbow, with the moon as their light: pale, almost
   white, only near a full moon. A moonbow only with a shower (1).
10. **Dust haze.** Off desert coasts: a milky, yellowish sky, a small dull sun one can look at, no clear
    horizon, flat light; the sunsets in it dim and red.
11. **St Elmo's fire.** In a thunderstorm at night, a violet-blue brush of light, steady with a faint
    shimmer, never flashing. The view has no mast of its own ("just the outside"), so it stands on a passing
    ship's mastheads, and faintly on the window's rim. *To be decided: whether the rim may glow.*

The settings get *showers*, *gusts*, *hail* and *frost* under *How often*; the barometer and the scene
creator the new weathers (overcast, pack ice, the eye, dust).

## Order

Each step is a branch of its own: tested, timed, looked at, and merged when approved.

| | Step | Why then |
| --- | --- | --- |
| 1 | Measure covered pixels; depth for the great seas if it pays (part 2) | makes room in the slowest view |
| 2 | Coasts baked and lit (part 1) | makes room at landfalls, and part 3 needs it |
| 3 | Legs from land to land (part 3) | |
| 4 | Showers and wind (1, 2) | the most seen |
| 5 | Overcast and fronts (4, 3) | fronts need the overcast |
| 6 | Dust, moon halos, the eye (10, 9, 8) | mostly ahead, so cheap |
| 7 | Low fog and sea smoke, frost (7, 6) | |
| 8 | Hail and sleet, pack ice, St Elmo's fire (5, 6, 11) | the tightest budgets, once there is room |

## Each step is done when

- `everything_keeps_its_time` has its views in it and none is over 12 ms; `the_sunrises_and_sunsets` too;
- `a_change_keeps_its_pace` has no frame over 15 ms, and `a_change_has_no_seam` and
  `the_sky_changes_unseen` pass;
- `every_pipeline_comes_up` and `the_benchmark_leaves_nothing_out` know the new pipelines;
- the shader check shows no frame shader under four threads that had them, and the new sizes are recorded;
- start-up is timed with and without the cache;
- its pictures have been looked at by day, dusk and night, and [porthole.md](porthole.md) says how it is.
