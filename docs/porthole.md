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
| Fog | dawn, morning, night | white-grey | fading out within metres; a lighthouse's beams turning in it |
| Moonlit night | night | stars, the moon | the moon's glitter |
| High latitude | morning to dusk, night | pale, a low sun; the aurora at night | steel-blue; icebergs on the horizon |
| Sunset landfall | dusk | orange | gold; an island or a coast, a ship hull down off it |
| Doldrums | midday, afternoon | hazy, fair cumulus | glassy, mirroring the clouds |
| Starry night | night | no moon; the Milky Way overhead | black |
| Snow showers | morning to afternoon | grey, low | snow blown past in gusts and flurries, large and blurred close by and small far off, sheets of it hanging from the clouds, and heaped on the window's ledge; icebergs |
| Thunderhead | afternoon, dusk, night | a storm towering far off, its anvil drawn out; lightning in it at night | slight |
| Thunderstorm | afternoon, dusk, night | black overhead | rough; rain in sheets, lightning |
| Lightning storm | afternoon, dusk, night | bolt upon bolt, forking down to the sea and crawling along the cloud | rough; rain |
| Hurricane | midday, afternoon, night | dark, torn | seas like hills, breaking; the ship rides up some and dips under others, green water over the glass; driving rain, lightning |

The storms come in grades: a thunderhead far off, a squall passing, a thunderstorm overhead, a
lightning storm, a gale, and a hurricane.

One weather turns to the next over the twelve seconds before the change of stop and the twelve after
it (`porthole::TURN`), all of it in view. The next sky comes up from the horizon, heavy weather with
an edge, fair melting into fair; the thinnest of the old clouds go first and the thickest of the new
come first, so they shrink and swell. The light goes with it, the sea is slower to get up and slowest
to lie down, and a storm's rain is over before the sky opens and starts after it has closed. What
stands on the horizon slides off astern and fades into the haze, and what the next stop has comes in
from ahead. Only where the ship arrives at once (at an order on the barometer, a new scene, or as the
porthole opens) does something hide the glass for a moment: a sea, or fog, rain or snow closed in
(`porthole::Cover`). The ship
rolls and pitches with the swell, more in a gale, where the sea sometimes climbs over the glass.
She makes five knots (`porthole::WAY`), and what floats in the sea falls astern by that, so the near
goes by quickly and the horizon hardly moves. The HUD gives the weather, the ship's time, its position and course, the wind, the sea and the
barometer, then the last three entries of the log.

A swipe to the left runs time on to the next weather, one to the right back to the last, and more add
up: the sun, the moon and the clouds sweep over, what passes hurries by, one weather turns to the next in
a second or two, and time slows as it gets there. The sea, the ship and the rain keep their pace, and
lightning, fireworks and all else that flashes is left out until time runs as usual
(`src/porthole/passage.rs`).

## The sights

One or two sights pass in most stops, now and then up to four and at times none, chosen from those
that suit its weather and hour, the rare less often (two to four are dealt to a stop, and half of
all come: `sights::COMES`); none comes in the changes of stop, and no two that fill the view come at once. Each enters the
log, in the ship's time, when it is first seen. The kraken is mostly not there to be chosen, however
little else suits a storm.

| | Sights |
| --- | --- |
| Common | gulls keeping up with the ship on the wind, flapping to climb and dropping to the water; flying fish gliding in skimming arcs; a barque, a steamer trailing smoke or a trawler, her lamps lit at night; lightning far off; shooting stars and the odd fireball; fish darting through the glowing wake on a dark night; a satellite crossing the stars; storm petrels fluttering over the crests; puffins whirring past in a string |
| Uncommon | dolphins leaping alongside; a whale blowing, rolling and sounding, flukes raised; an albatross gliding on stiff wings; gannets folding into darts and plunging; a halo and sun dogs round a low sun; seals or penguins on a floe, one sliding off; a turtle coming up to breathe; a fishing fleet's lamps strung along the horizon; orcas passing, the bull's fin standing high; a shark's fin keeping up with the ship |
| Rare | a whale breaching; a waterspout lowering from a squall; the green flash at sunset or sunrise; the aurora flaring; an iceberg calving; a corked bottle drifting by; a meteor shower flying out from its radiant |
| Great | a total eclipse of the sun, the whole scene darkening under it; a great comet; a fireball lighting the sea; a rocket going up; fireworks over a harbour; hundreds of sky lanterns; an airship; a volcano erupting on the horizon; the sun's shafts through a storm; a double rainbow; a towering iceberg with an arch worn through it; a lighthouse in a storm; the Flying Dutchman; the kraken |

A rainbow stands opposite the sun, and the window always faces it, so by rights none could be seen:
the halo and sun dogs, which stand round it, are what a low sun shows. Of these and the sun's
shafts, which each fill the sky, there is one at a time. The double rainbow is a
licence, taken only under storm cloud, where the sun is hidden.

## The barometer and the logbook

A long press on the porthole opens a brass barometer, the weathers round its dial and its needle on
the one the ship is in. A finger taken round the dial turns it; under the weather at the top it says when that
weather next comes (looking three days ahead), and a tap on the face sails on to that stop, through
the mist. Its second page, the logbook, holds the voyage's last forty entries: each
stop's weather and position, and each sight as it was first seen. A tap outside the dial closes it.

## The settings

The barometer's third page. Each choice is taken up at once and kept in `porthole.toml`, next to
`config.toml`; the benchmark leaves them out, so its results compare.

| Setting | Options |
| --- | --- |
| Details pill | `off`; `short`: the weather, the time and the latest sights; `full` |
| Time of day | `auto`: a day in half an hour; `system`: the clock on the wall, sunrise and sunset where they are at the time of the year in the middle of Europe; `dawn`, `noon`, `evening` or `night` |
| Season | `auto`: a day of each, one after another; `system`: the calendar's, as the north has it; `spring`, `summer`, `autumn` or `winter`. Snow comes in winter alone; gales, ice and aurora in all but summer; the doldrums and lightning storms in summer; hurricanes in summer and autumn; thunderheads in spring and summer; trade winds, squalls and thunderstorms in all but winter; the rest in any (`Condition::seasons`). A scene with a weather of its own has it in any season |
| How often | for each sight, the coastlines, the seas over the glass and the storms' lightning: `off`, `rare`, `normal` or `often` |

At an hour that is set, each stop plays the same hundred seconds of the day again,
the sun and the moon going on through them and back (`porthole::settings::Hours`), under each weather that suits the hour in turn.

## The scene creator

The barometer's fourth page makes a scene to order. It is laid over the settings, which are not
changed by it (`porthole::scene`), and lasts until *Back to the voyage* is tapped or the app starts
again.

| Choice | Options |
| --- | --- |
| Time | as saved, dawn, noon, evening, night |
| Weather | any that comes, or one for every stop, at the hours it comes in |
| Landscape | as saved, open sea, or one of the seventeen coasts, in any weather |
| Events | none; mild: birds, sea life, ships, lighthouses and plays of light; all |
| How often | against the settings: fewer, as saved, more, many; what is set to `off` stays off |

A weather that does not come at the time picked moves the time, and the other way round leaves the
weather open. A scene begins at a new stop, out of the mist. *Events* are the sights: a storm's own
lightning and seas belong to its weather.

## How it is drawn

- **The heavens.** The gradient, the sun's glow, the clouds and the aurora change too slowly to
  show from one frame to the next, so they are drawn ahead into a wide strip by bearing and
  elevation, a slice of it a frame. The clouds' shapes come from two more strips, this stop's and the
  next's, whose clouds are baked while this one's are shown, eight columns of 1,024 a frame
  (`porthole_clouds.wgsl`). As one weather turns to the next the heavens are drawn from both, so a
  frame pays nothing for it; only at the change itself are all of them drawn in one frame. The clouds are volumes: a ray is followed through the layer, and from
  points in it towards the light, through a small repeating cube of billows and wisps that is baked
  once. A stop has one of fourteen kinds, its weather's: fair cumulus, towers, streets, bands,
  lenses, cirrus, a mackerel sky, a few, none, and for thick weather rolls, storm, mammatus and
  scud; the thunderhead is a volume of its own, domes heaped into a tower under a fibrous anvil.
- **Sunrise and sunset.** The sun crosses the horizon in the middle of a stop, the day's first and
  its evening's, so all of it is in view. It is worked out with the heavens (`DUSK`, pipelines of
  their own), so a frame pays nothing for it: bands of embers, gold, rose and violet that sink
  after the sun, with the earth's shadow and a belt of rose coming up on the other side; clouds lit
  from under, those overhead going dark first; and on some days rays fanning out. A sunrise is
  paler, with smoke on the water; in the high latitudes ice in the air stands the light up in a
  pillar; fog glows with it. No two stops have the same hue (`Light::dusk`). The sun's disc is
  flattened, red at its foot and mirrored where it touches the sea, and the evening star, or the
  morning's, is out before the other stars.
- **The sky.** The frame reads the heavens once, and adds the sun's disc, the moon (its face
  baked once, lit for its phase), lightning and the Milky Way. That is baked once, in detail (many
  octaves of noise for its star clouds and dust, and its own faint stars at about a pixel of the
  frame to a texel), and kept on disk under the user's cache directory, named for the shader that
  made it, so it is baked once per shader change rather than at every start
  (`SPOTIFY_ROUND_BAKE_CACHE=0` turns the keeping off).
- **The stars.** 1,200 strewn over the sky ahead, a quad each, no larger than it shows, laid over
  the sky: dimmed by the clouds before them, hidden by the moon and by every sight.
- **The sea.** It is drawn in three strips, each by a pipeline with only what shows there (`ZONE`):
  far off, where its crests stand over the horizon and its sets show; near by, where the hull's wash
  is; and between. Each pixel's view ray meets the sea plane; two layers of a small repeating tile of
  waves, the swell and the chop across it, give its slope, which reflects the heavens, the sun's
  or moon's glitter and, where it is steep enough for the weather, foam. It ends
  7 km off, where it curves away, short of where the haze would hide it on a clear day; the waves
  too small to draw there still tilt it, so it reflects the sky higher up and ends in a line. In a
  fresh wind and up, the far seas heave over that line, the higher the harder it blows (`lumps`):
  the swell's own crests, a row 110 m off and two at 260 m, so they run as waves do and the near ones
  fall astern faster. Where the waves are too small to draw, the sets they run in still show, as bands
  of rougher water with the whitecaps in patches on them. The next weather's sea is sailed into: it is
  on the horizon ahead first, comes nearer and passes (`sea_come`, in the turning pipelines alone); a
  hurricane's hills too, which lie down from afar as she leaves them (`stands`).
- **The glass.** The sea and the sky are drawn apart, each up to the horizon, and the window's
  rim over them as a thin ring. Raindrops, simulated on the CPU, run down and
  astern, as the ship runs through the rain (`blown`), are a quad each, the scene drawn
  again in it, bent and upside down. The rain's streaks and the snow's flakes are small quads too.
- **The wave.** Laid over all of it, in a gale and at some arrivals: a waterline lapping along
  the glass, the light going from turquoise to deep blue under it, shafts, foam and bubbles. The
  scene is not drawn where the water lets nothing through.
- **The mist.** Laid over all of it at the other arrivals: two layers of baked billows drifting apart, the sun or the
  moon glowing through. Where it is solid the view behind is not drawn, and as it closes in the
  sea is smoothed and the gale's streaks fade out, which it would hide.
- **The sights.** Before the view, the sights are drawn into a layer of their own: every moving
  part (a bird, a back, a splash, a ship, a streak) is a quad over the part of the glass it covers,
  posed on the CPU from simple curves of the clock, and drawn by its kind's own small pipeline.
  A firework's sparks, the lanterns and the kraken's arms are many small quads each, placed by
  vertex shaders of their own, so the empty glass between them costs nothing. A large sight is
  several shapes, none larger than what it shows: the volcano is its glow, its ash, its mountain
  and its light in the sea. What shines over the sea lies on the same waves the view draws.
  The view reads the layer once, only in the band of the glass the shapes are in, at the point the
  glass bends its pixel to, so drops refract the sights and the mist hides them. The landmarks on
  the horizon and their reflections are drawn this way too, and the coasts: white cliffs, a port
  city, mountains, islands, a low shore with windmills, sea stacks, a palm beach, a desert, an
  old town on its hill, a wind farm or a castle, and a fjord or a glacier in the high latitudes, at about
  one stop in three in clear weather (`sights::coast_of`), and at most landfalls. Snow peaks, a volcanic
  island, limestone towers and red mesas are seen in the round (`terrain`): a map of worn mountains'
  heights is baked once (`fs_bake_land`), a pixel looks in from the shore for the first land as high as
  it, and that is lit as it slopes, in the shadow of what stands towards the lamp, paler the further
  in. A coast is
  worked out ahead with the heavens, a slice a frame, into rows below theirs; the layer only reads
  it.

## Cost

- **A pipeline a part.** Each part's shader is specialised to the condition and to what of it is
  in view at that hour (the sun's disc, the moon, the stars, the gale's lightning or green
  water); a frame takes those with the least that covers it. The blending of one weather
  into the next has pipelines of its own (`TURNING`), so a settled weather's have none of it: the
  heavens have a small one for each kind of sky, each strip of clouds, and each kind that turns to
  another (`porthole::Heaven`). What decides a part's cost on the
  V3D is its instructions, and whether it keeps to 32 registers, past which it runs two threads
  instead of four; `deploy/v3d-shaderdb/baseline.txt` has both for every shader.
- **A pipeline a kind of sight,** each shading only the quads of its kind into a half-float
  layer; at most 32 shapes a frame. With nothing in it the layer is not drawn again. What is
  all soft glow or smoke (`sights::SOFT`: a volcano's ash, a lighthouse's beams, shafts of sun) is
  drawn half as large first, and laid by one quad: over the sky, straight in the frame (`fs_soft`),
  and in the layer only what is under the horizon, or all of it when drops on the glass show the
  layer too. So a plume or a halo as high as the glass does not make the layer so. The layer is
  only as high as the band its shapes are in needs (`sights::HEIGHTS`): to clear and keep all of it
  takes 2 ms.
- **Nearest first.** A hurricane's great seas are drawn from the nearest out and the sky after
  them, with a depth that never leaves the GPU's tiles, so what a sea hides is not worked out
  (`lens::Overlay::hides`).
- **Baked once.** The wave tile, the moon's face, the mist's billows and the Milky Way.

What did not pay: branches round small parts of a pixel's work. Geometry that leaves the pixels out
does.

`cargo test --release lens::tests::frame_time -- --ignored` times it with the other lens scenes;
`porthole::tests::previews` writes each condition, a day, the mists and every sight to
`LENS_PREVIEW_DIR`.
