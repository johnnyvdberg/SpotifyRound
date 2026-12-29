# The Porthole

One of the idle visualisers (see the [feature overview](features.md)): the sea and the sky through
a ship's porthole, over a voyage of thirty-minute days. The code is `src/porthole.rs` and
`src/porthole/sights.rs`; its shaders are `src/shaders/lens/porthole.wgsl` (the view) and
`src/shaders/lens/porthole_sights.wgsl` (what passes it). The plumbing it shares with the
[observatory](observatory.md) and the [microscope](microscope.md) is in `src/lens.rs`; how it came
to be is in [the plan](porthole-plan.md).

<p align="center"><img src="porthole.jpg" width="660" alt="The eight conditions, and twelve of the sights"></p>

## The day

A day lasts thirty minutes: dawn, morning, midday, afternoon, dusk and night, the sun crossing
the window from left to right and the moon after it, then the next day begins. The weather holds
for a hundred seconds a stop, then changes to another that suits the hour, never the same one
twice running:

| Condition | When | Sky | Sea and glass |
| --- | --- | --- | --- |
| Calm dawn | dawn | low sun, pink to gold | a long glassy swell |
| Trade winds | morning to afternoon | blue, cumulus | deep blue, whitecaps |
| Squall | midday, afternoon | a grey wall coming in | darkening; rain on the glass, drops running down |
| Gale | midday, afternoon, night | dark, torn | breaking crests, green water over the glass, lightning |
| Fog | dawn, morning, night | white-grey | fading out within metres; a lighthouse's beam turning |
| Moonlit night | night | stars, the moon | the moon's glitter |
| High latitude | morning to dusk, night | pale, a low sun; the aurora at night | steel-blue; icebergs on the horizon |
| Sunset landfall | dusk | orange | gold; an island, a ship hull down off it |
| Doldrums | midday, afternoon | hazy, fair cumulus | glassy, mirroring the clouds |
| Starry night | night | no moon; the Milky Way overhead | black |
| Snow showers | morning to afternoon | grey, low | snow driving past the glass; icebergs |
| Thunderhead | afternoon, dusk, night | a storm towering far off, its anvil drawn out; lightning in it at night | slight |
| Thunderstorm | afternoon, dusk, night | black overhead | rough; rain in sheets, lightning |
| Hurricane | midday, afternoon, night | dark, torn | white with foam, a steep roll, driving rain, green water, lightning |

The storms come in grades: a thunderhead far off, a squall passing, a thunderstorm overhead, a
gale, and a hurricane.

Between stops a sea mist rolls over the glass for a few seconds and clears on the next. The ship
rolls and pitches with the swell, more in a gale, where the sea sometimes climbs over the glass.
The HUD gives the weather, the ship's time, its position and course, the wind, the sea and the
barometer, then the last three entries of the log.

## The sights

Two to four sights pass in each stop, chosen from those that suit its weather and hour, the rare
less often; none comes in the mists, and no two that fill the view come at once. Each enters the
log, in the ship's time, when it is first seen.

| | Sights |
| --- | --- |
| Common | gulls wheeling and dropping to the water; flying fish gliding in skimming arcs; a barque, a steamer trailing smoke or a trawler, her lamps lit at night; lightning far off; shooting stars and the odd fireball; fish darting through the glowing wake on a dark night; a satellite crossing the stars; storm petrels fluttering over the crests; puffins whirring past in a string |
| Uncommon | dolphins leaping alongside; a whale blowing, rolling and sounding, flukes raised; an albatross gliding on stiff wings; gannets folding into darts and plunging; a halo and sun dogs round a low sun; seals or penguins on a floe, one sliding off; a turtle coming up to breathe; a fishing fleet's lamps strung along the horizon; orcas passing, the bull's fin standing high; a shark's fin cutting slowly across |
| Rare | a whale breaching; a waterspout lowering from a squall; the green flash at sunset or sunrise; the aurora flaring; an iceberg calving; a corked bottle drifting by; a meteor shower flying out from its radiant |
| Great | a total eclipse of the sun, the whole scene darkening under it; a great comet; a fireball lighting the sea; a rocket going up; fireworks over a harbour; hundreds of sky lanterns; an airship; a volcano erupting on the horizon; the sun's shafts through a storm; a double rainbow; a towering iceberg with an arch worn through it; a lighthouse in a storm; the Flying Dutchman; the kraken |

A rainbow stands opposite the sun, and the window always faces it, so by rights none could be seen:
the halo and sun dogs, which stand round it, are what a low sun shows. The double rainbow is a
licence, taken only under storm cloud, where the sun is hidden.

## The barometer and the logbook

A long press on the porthole opens a brass barometer, the weathers round its dial and its needle on
the one the ship is in. A swipe turns the dial; under the weather at the top it says when that
weather next comes (looking three days ahead), and a tap on the face sails on to that stop, through
the mist as a swipe would. Its second page, the logbook, holds the voyage's last forty entries: each
stop's weather and position, and each sight as it was first seen. A tap outside the dial closes it.

## How it is drawn

- **The sky.** The gradient, the sun or the moon (its face baked once, lit for its phase) and
  their glow are worked out each frame; the clouds come from a wide strip baked again each stop
  and as they drift, the stars from a hash. The thunderhead is part of the cloud strip: a column
  heaped with rounded billows (a cellular pattern, so the light catches each heap) flaring into
  an anvil. The Milky Way is baked once, in detail (many octaves of noise for its star clouds and
  dust, and its own faint stars at about a pixel of the frame to a texel), and kept on disk under
  the user's cache directory, named for the shader that made it, so it is baked once per shader
  change rather than at every start (`SPOTIFY_ROUND_BAKE_CACHE=0` turns the keeping off); the
  frame reads it with one lookup. Snow is drawn over the view, three depths of flakes from a
  hash.
- **The sea.** Each pixel's view ray meets the sea plane; four rounded wave trains and a small
  baked tile of ripples give its slope, which reflects the sky, the sun's or moon's glitter and,
  where it is steep enough for the weather, foam; haze thickens towards the horizon.
- **The glass.** Up to 64 raindrops and their streaks run down it, simulated on the CPU; each
  square of an 8 × 8 grid has a bit for each that reaches it. A pixel under a drop sees the scene
  at a bent view, the scene upside down in it.
- **The sights.** Before the view, the sights are drawn into a layer of their own: every moving
  part (a bird, a back, a splash, a ship, a streak) is a quad over the part of the glass it covers,
  posed on the CPU from simple curves of the clock, and drawn by its kind's own small pipeline.
  A firework's sparks, the lanterns and the kraken's arms are many small quads each, placed by
  vertex shaders of their own, so the empty glass between them costs nothing. What shines over the
  sea lies on the same waves the view draws.
  The view reads the layer once, at the point the glass bends its pixel to, so drops refract the
  sights and the mist hides them. The landmarks on the horizon and their reflections are drawn
  this way too.

## Cost

One draw for the sights' layer, then one for the view, from one uniform block, only the round
panel shaded.

- **A pipeline a view.** The view's shader is specialised to each condition and to what of it is
  in view at that hour (the sun's disc, the moon, the stars, drops, the mist, the aurora, the
  gale's lightning or green water); a frame takes the one with the least that covers it. Forty
  pipelines, 677 to 1221 instructions on the V3D, none spilling.
- **A pipeline a kind of sight.** Thirteen, from 78 instructions (a streak) to 857 (the
  landmarks), each shading only the quads of its kind into a half-float layer the view then
  reads; at most 32 shapes a frame. With no sight on the glass the layer is not drawn again.
- **Baked.** The clouds' strip each stop, the wave tile and the moon's face once.

`cargo test --release lens::tests::frame_time -- --ignored` times it with the other lens scenes;
`porthole::tests::previews` writes each condition, a day, the mists and every sight to
`LENS_PREVIEW_DIR`.
