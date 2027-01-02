// The porthole (`src/porthole.rs`): the sea and the sky through a ship's
// round window, over a day of half an hour. Field units: the glass's edge at
// radius 1, y up.
//
// A view ray is in the level frame: x to the right of the view, y up, z out
// through the glass. The ship's roll lifts and drops the horizon (the view's
// pitch) and its pitch tilts it.

struct Params {
    // Centre x, y and the glass's radius in pixels; one pixel in field units.
    frame: vec4<f32>,
    // The cosine and sine of the horizon's tilt, and of the view's pitch.
    view: vec4<f32>,
    // The tangent of half the field of view, the eye's height over the
    // sea in metres, and how fast the sky's haze thins upwards (one over
    // its scale height in sines of elevation); how fast waves fade with the
    // square of their distance, as a pixel's footprint outgrows them.
    optics: vec4<f32>,
    // The sun's direction and its disc's angular radius; its disc's colour
    // and the strength of its glow in the sky.
    sun: vec4<f32>,
    sun_light: vec4<f32>,
    // Where the moon is on the glass (field units) and how many radii a
    // field unit is; its light and earthshine; and its face's right, up
    // and middle along the sun, for its phase.
    moon: vec4<f32>,
    moon_light: vec4<f32>,
    // How much of the Milky Way there is.
    moon_phase: vec4<f32>,
    // The sky at the zenith and how much the stars show; at the horizon and
    // the haze's density a metre.
    zenith: vec4<f32>,
    horizon: vec4<f32>,
    // The glow round the sun; the sea's own colour under the surface, and how
    // far over the horizon the far seas heave, a sine. With the glow, how much
    // the sea glows, or of a hurricane's how high its seas stand, 0 to 1.
    glow: vec4<f32>,
    water: vec4<f32>,
    // The clouds: shaded and lit colours; the direction the light on them
    // comes from (the sun, or the moon at night). With the first, how much
    // wash there is along the hull; with the second, how much less the rain
    // or the snow veils the clouds than the sea.
    cloud_shade: vec4<f32>,
    cloud_lit: vec4<f32>,
    light: vec4<f32>,
    // The cloud strip (`fs_bake_clouds`): how far the clouds have drifted
    // since it was baked (radians of azimuth), one over its span, and one
    // over the sine of the highest elevation it holds.
    strip: vec4<f32>,
    // For the bake: its middle, in the drifting clouds' azimuth, and the
    // kind of cloud (`porthole::Clouds`); the stop's seed (x, y and w) and
    // the thunderhead's bearing; where the light is from, by the clouds'
    // bearings. For the bake too, the strip's first row; for a frame, how hard
    // it snows (y) and how much the sun or the moon shines through the clouds.
    bake: vec4<f32>,
    bake_seed: vec4<f32>,
    cloud_sun: vec4<f32>,
    // The waves: the two layers' slopes (each the wave tile's slope times
    // its height over its length), and tiles a metre.
    waves: vec4<f32>,
    // Where each layer's tile is, in tile units: the ship's way and the
    // waves' own travel.
    wave_shift: vec4<f32>,
    // The glitter's colour (the sun's, or the moon's at night) and how
    // smooth the sea is for it; whitecaps' colour and the height past which
    // the waves break.
    glint: vec4<f32>,
    foam: vec4<f32>,
    // The rain: how hard it falls (0..1), seconds (wrapping, also for the
    // fog's drift), the cosine and sine of the
    // streaks' slant.
    rain: vec4<f32>,
    // Drops on the glass: middle, radius and the trail it has left above
    // it, field units.
    drops: array<vec4<f32>, 64>,
    // A wave over the glass: its line's height (field units), how
    // long since it came (seconds), seconds (wrapping); the lightning: the
    // brightest bolt's light, the clouds' flash, and that bolt's bearing at
    // the sea and the sine of its top's elevation. With the wave, how much
    // foam a gale blows into streaks.
    green: vec4<f32>,
    flash: vec4<f32>,
    // The bolts, two each: where it leaves the cloud and where it ends, on
    // the level glass; a seed, how bright it is and its branches, and how
    // high the sea is there.
    bolts: array<vec4<f32>, 8>,
    // A lighthouse on the horizon (in fog): its bearing, how far across the
    // view its beam points, how bright it shows, and how far at the ship.
    beacon: vec4<f32>,
    // The first column of the heavens, or of the clouds, drawn this frame; the aurora's strength, how much ships' lamps show, seconds.
    scene_look: vec4<f32>,
    // At a change of stop, and in a wave: the light there is; how far the
    // weather has closed in, 1 when nothing of the view shows; the band
    // of the glass the sight layer's shapes are in: its middle and half its
    // height (less than nothing when there are none), from y; and the radius
    // within which nothing is drawn of the sea and the sky.
    mist: vec4<f32>,
    mist_edge: vec4<f32>,
    // The wave over the glass (`green` has its line): how rough it is;
    // whether a wave hides the change of stop, not the weather; how far it
    // is running off; how white with air it is, having just struck.
    wave: vec4<f32>,
    // The great seas: each its waves a metre (radians) along and out, its
    // phase at the ship and its height; the eye's height over them, and how
    // high they stand against the sky (height over distance) at the left of
    // the view, its middle and its right.
    swell: array<vec4<f32>, 6>,
    // Which of their sheet's quads nearer ones hide, a bit each.
    hidden: array<vec4<u32>, 21>,
    // One weather turning to the next: how far the next one's sky has come,
    // 0 to 1, how soft its edge is, which side it leads on; and how much of
    // a fog's banks there is.
    turn: vec4<f32>,
    // Where its clouds and the next one's are baked: the first row of each
    // strip, and how many columns on from the heavens' they lie.
    strips: vec4<f32>,
    // The next weather's sea as it comes: `waves.xy`, `foam.w`; how far it has
    // come, 0 to 1. How far over the horizon the seas of each heave; how far a
    // hurricane's have got up, and whether they come (1) or go (0), or for any
    // other how far it is from being one.
    next_sea: vec4<f32>,
    heaves: vec4<f32>,
    // The sets the swell runs in: where their tile is, and tiles a metre. Last,
    // how far along a drop on the glass runs for as far as it does down.
    sets: vec4<f32>,
    // The first of the glass's rows that the sights' layer holds, and how many.
    layer: vec4<f32>,
    // The sunrise or the sunset: how much there is of it, 0 to 1; whether the
    // sun rises (0) or sets (1); its hue, gold (0) to crimson; how much its
    // rays show.
    dusk: vec4<f32>,
    // The rectangle of the glass the soft sights are laid over the sky in.
    soft: vec4<f32>,
    // The shapes drawn into the sight layer (`porthole_sights.wgsl`).
    shapes: array<Shape, SHAPES>,
};

// A shape in the sight layer: the rectangle of the glass it covers (field
// units, low corner then high), and what its kind makes of three more.
struct Shape {
    area: vec4<f32>,
    a: vec4<f32>,
    b: vec4<f32>,
    c: vec4<f32>,
};

const SHAPES: u32 = 32u;

@group(0) @binding(0) var<uniform> u: Params;
// The cloud strip (`fs_bake_clouds`), and below it the wave tile
// (`fs_bake_waves`).
@group(0) @binding(1) var baked: texture_2d<f32>;
@group(0) @binding(2) var baked_sampler: sampler;
// The sights drawn this frame, premultiplied (`fs_sight_*`).
@group(0) @binding(3) var sights: texture_2d<f32>;
// The wave tile alone, repeating: `wave_tile`.
@group(0) @binding(4) var waves: texture_2d<f32>;
@group(0) @binding(6) var repeating: sampler;
// The soft sights, glows and smoke, half as large.
@group(0) @binding(7) var softly: texture_2d<f32>;

// Which condition this pipeline draws (`Condition` in porthole.rs): each
// keeps only what it shows.
override CONDITION: i32 = 0;
// What of the sky is in view (`porthole::Pipeline`): the sun's disc, the
// moon, the stars; and whether
// there are drops on the glass. A pipeline has only what it shows.
override SUN: bool = false;
override MOON: bool = false;
override STARS: bool = false;
override DROPS: bool = false;
// For the gale, what is happening: lightning (1) and green water over the
// glass (2), a bit each; otherwise left out.
override EVENTS: u32 = 0u;
// Whether one weather is turning to another. Only then is there any blending:
// a settled weather's pipelines have none of it (`porthole::Pipeline`). The
// heavens then are of both, and have a fog's banks if either has (`BANKS`);
// settled, their clouds' strip starts at row `STRIP_ROW` (`porthole::Heaven`).
override TURNING: bool = false;
override BANKS: bool = false;
// For the heavens, whether the sun rises or sets (`u.dusk`).
override DUSK: bool = false;
// Whether the sea is turning to or from one with whitecaps, or with crests on
// the horizon, that this weather's own has not.
override ROUGH: bool = false;
// Which strip of a flat sea it draws, each with a pipeline that has only what
// shows there: far off, where its crests stand over the horizon and its sets
// show; under the glass, where the hull's wash is; and what is between, with
// neither. Or all of it, as in a drop.
override ZONE: i32 = 0;
const FAR: i32 = 1;
const MIDDLE: i32 = 2;
const NEAR: i32 = 3;
// How steeply down it is to where the far strip ends, and to where the near one
// begins (a little before the wash, as the bevel bends the view), sines.
const FAR_DOWN: f32 = 0.15;
const NEAR_DOWN: f32 = 0.22;
override STRIP_ROW: f32 = 0.0;
// The strip's share of the baked texture's height.
const STRIP_ROWS: f32 = 512.0;
// The heavens' rows: the strip's, and below them the coast's
// (`porthole::HEAVENS`).
// The coast is longer than the texture is wide, so it lies there in two bands,
// one below the other, which share a few columns.
const COAST_ROWS: f32 = 320.0;
const BAND_ROWS: f32 = 160.0;
const BAND_SHARED: f32 = 4.0;
const HEAVENS_ROWS: f32 = STRIP_ROWS + COAST_ROWS;
const BAKE_SIZE: vec2<f32> = vec2<f32>(1024.0, 2304.0);
// The wave tile's side in texels, its first row and column a copy of its
// last's neighbours, so it repeats without a seam.
const TILE: f32 = 256.0;
// The mist's billows, a tile as the waves' is: its corner.
const MIST_AT: vec2<f32> = vec2<f32>(512.0, 512.0);
const ROCK_AT: vec2<f32> = vec2<f32>(768.0, 512.0);
// The land's heights, a tile of `LAND` texels: its corner.
const LAND_AT: vec2<f32> = vec2<f32>(0.0, 1792.0);
const LAND: f32 = 512.0;
// How many of its faces, and of its grains, the rock's tile is wide.
const FACETS: f32 = 16.0;
const GRAINS: f32 = 32.0;
// The moon's face, baked beside the wave tile: its corner and side in texels.
const MOON_AT: vec2<f32> = vec2<f32>(256.0, 512.0);
const MOON_SIDE: f32 = 128.0;

fn rain_shown() -> bool {
    // The squall, the gale, the thunderstorms and the hurricane.
    return CONDITION == 2 || CONDITION == 3 || CONDITION == 12 || CONDITION == 13 || CONDITION == 14;
}

fn fog() -> bool {
    return CONDITION == 4;
}

// Weathers whose cloud is so thick that neither the sun nor the moon has a
// glow in it or an edge on it; under a thunderstorm's or a hurricane's
// (`pathless`) there is no path of light on the sea either.
fn sunless() -> bool {
    return lightning_shown();
}

fn pathless() -> bool {
    return CONDITION == 12 || CONDITION == 13 || CONDITION == 14;
}

fn moonlit() -> bool {
    return CONDITION == 5;
}

fn high_latitude() -> bool {
    return CONDITION == 6;
}

fn landfall() -> bool {
    return CONDITION == 7;
}

// A gale or a hurricane.
fn gale() -> bool {
    return CONDITION == 3 || CONDITION == 13;
}

// A gale, a hurricane, a thunderstorm or a lightning storm.
fn lightning_shown() -> bool {
    return gale() || CONDITION == 12 || CONDITION == 14;
}

fn milky_way() -> bool {
    return CONDITION == 9;
}

// Seas that glow where they break: a clear night's, moonlit or not.
fn glowing() -> bool {
    return moonlit() || milky_way();
}

// Seas too calm to break (`Weather::breaking` out of their waves' reach):
// a calm dawn's, fog's, the doldrums'. A starry night's is too, but without
// its whitecaps the compiler finds it four threads, which run slower.
fn calm() -> bool {
    return !ROUGH && (CONDITION == 0 || CONDITION == 4 || CONDITION == 8);
}

// Seas whose far crests stand over the horizon (`water.w`): those of a wind
// of force 4 and up, but a hurricane's.
fn heaving() -> bool {
    return ROUGH || CONDITION == 1 || CONDITION == 2 || CONDITION == 3 || CONDITION == 6
        || CONDITION == 10 || CONDITION == 12 || CONDITION == 14;
}

// A hurricane, whose seas are a sheet of hills (`vs_swell`) instead of flat.
fn towering() -> bool {
    return CONDITION == 13;
}

fn snow() -> bool {
    return CONDITION == 10;
}

fn stars_shown() -> bool {
    return STARS;
}

// What is `flat_` on a flat sea and `tall` where a hurricane's stand, as far as
// they do; likewise what only a clear night's sea has, by how much.
fn stood(flat_: f32, tall: f32) -> f32 {
    if (TURNING) {
        return mix(flat_, tall, u.glow.w);
    }
    return tall;
}

// Point `p` of the glass on the level: turned back by the roll.
fn level(p: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(u.view.x * p.x + u.view.y * p.y, u.view.x * p.y - u.view.y * p.x);
}

// The view ray through field point `p`.
fn ray(p: vec2<f32>) -> vec3<f32> {
    return normalize(way(p));
}

// It, but for its length: straight in `p`, so it may be interpolated.
fn way(p: vec2<f32>) -> vec3<f32> {
    let q = level(p) * u.optics.x;
    let c = u.view.z;
    let s = u.view.w;
    return vec3<f32>(q.x, q.y * c + s, c - q.y * s);
}

// `atan2(d.x, d.z)` for a direction ahead (within 45° of it, and held there
// past that), to a hundred-thousandth: half of what the exact one costs.
fn bearing(d: vec3<f32>) -> f32 {
    let t = clamp(d.x / max(d.z, 1e-4), -1.0, 1.0);
    let s = t * t;
    return t * (0.99997726 + s * (-0.33262347 + s * (0.19354346 + s * (-0.11643287 + s * (0.05265332 - s * 0.0117212)))));
}

// The sun itself. Low over the sea the air flattens it and reddens its foot,
// cuts its edge into steps, and mirrors it in the warm layer on the water: it
// stands on a foot of its own light as it touches down. And how much it hides
// the glow before it, for its own colour to show.
fn sun_disc(d: vec3<f32>) -> vec4<f32> {
    let low = smoothstep(0.16, 0.02, u.sun.y);
    let near = exp(-max(d.y, 0.0) * 55.0) * low;
    var o = d - u.sun.xyz;
    // (Mirrored under this height.)
    let water = 0.005 * low;
    o.y = (water + abs(d.y - water) - u.sun.y) * (1.0 + 0.14 * low);
    o.x *= 1.0 + near * 0.07 * sin(d.y * 640.0 + u.scene_look.w * 0.35);
    let pixel = u.frame.w * u.optics.x;
    let shown = 1.0 - smoothstep(u.sun.w - pixel, u.sun.w + pixel, length(o));
    // Gold at its top, embers at its foot, and darker round its edge.
    let up = clamp(0.5 + 0.5 * o.y / u.sun.w, 0.0, 1.0);
    let hot = mix(vec3<f32>(0.9, 0.5, 0.3), vec3<f32>(2.3, 3.6, 5.0), up * up) * (1.15 - 0.4 * dot(o, o) / (u.sun.w * u.sun.w));
    return vec4<f32>(u.sun_light.rgb * mix(vec3<f32>(1.0), hot, low), low * 0.7) * shown;
}

// The bands of a sunrise or a sunset up from the horizon, `h` from 0 to about
// 1, from the side the sun is on (`side` 1) to the other, as `gradient`'s light.
fn bands(h: f32, side: f32) -> vec3<f32> {
    let sets = u.dusk.y;
    // Under the sun: embers, gold, peach, rose, violet, the blue of night. In
    // the morning the air is cleaner: rose, lemon, the palest green, then blue.
    var c = mix(vec3<f32>(0.80, 0.27, 0.14), vec3<f32>(0.92, 0.17, 0.02), sets);
    c = mix(c, mix(vec3<f32>(0.95, 0.55, 0.20), vec3<f32>(1.00, 0.34, 0.05), sets), smoothstep(0.0, 0.10, h));
    c = mix(c, mix(vec3<f32>(0.74, 0.60, 0.37), vec3<f32>(0.80, 0.37, 0.14), sets), smoothstep(0.08, 0.24, h));
    c = mix(c, mix(vec3<f32>(0.42, 0.45, 0.48), vec3<f32>(0.50, 0.20, 0.22), sets), smoothstep(0.20, 0.42, h));
    c = mix(c, mix(vec3<f32>(0.20, 0.29, 0.48), vec3<f32>(0.20, 0.12, 0.28), sets), smoothstep(0.38, 0.64, h));
    c = mix(c, mix(vec3<f32>(0.08, 0.16, 0.38), vec3<f32>(0.05, 0.07, 0.22), sets), smoothstep(0.58, 1.0, h));
    // Away from it: the earth's own shadow coming up, blue, the belt of rose
    // that lies on it, and lilac over that.
    var f = mix(vec3<f32>(0.33, 0.20, 0.26), vec3<f32>(0.11, 0.13, 0.24), smoothstep(0.03, -0.06, u.sun.y));
    f = mix(f, vec3<f32>(0.45, 0.20, 0.27), smoothstep(0.02, 0.16, h));
    f = mix(f, vec3<f32>(0.22, 0.17, 0.35), smoothstep(0.16, 0.46, h));
    f = mix(f, vec3<f32>(0.05, 0.08, 0.24), smoothstep(0.44, 1.0, h));
    return mix(f, c, side) * mix(vec3<f32>(1.04, 1.06, 0.86), vec3<f32>(1.08, 0.80, 1.06), u.dusk.z);
}

// The light of a sunrise or a sunset at bearing `az`, sine of elevation `e`:
// the bands sink after the sun, the upper first, and the light with them.
fn dusk_sky(az: f32, e: f32) -> vec3<f32> {
    let off = az - atan2(u.sun.x, u.sun.z);
    let under = max(-u.sun.y, 0.0);
    let h = max(e, 0.0) * (1.55 + 4.0 * under);
    return bands(h, exp(-off * off * 2.6)) * exp(-under * (4.5 + 11.0 * min(h, 1.0)));
}

// How much of the sun's light a cloud at bearing `az`, `e` up still catches once
// it is down, 0 to 1: those overhead go dark first, those far off towards it
// last, lit from under.
fn caught(az: f32, e: f32) -> f32 {
    let off = az - atan2(u.sun.x, u.sun.z);
    let edge = 0.95 + 7.5 * min(u.sun.y, 0.0) + 0.16 * exp(-off * off * 3.0);
    return smoothstep(edge + 0.16, edge - 0.16, e);
}

// The sun's rays fanning out over the sky from behind what is on the horizon,
// and the shade between them, -1 to 1.
fn rays(az: f32, e: f32) -> f32 {
    let from_sun = vec2<f32>(az - atan2(u.sun.x, u.sun.z), e - u.sun.y + 0.03);
    let far = length(from_sun);
    let turn = atan2(from_sun.x, from_sun.y);
    let t = u.scene_look.w * 0.012 + u.dusk.z * 40.0;
    let shaft = 0.62 * noise(vec2<f32>(turn * 5.5 + 9.0, t)) + 0.38 * noise(vec2<f32>(turn * 15.0 + 31.0, t * 1.7));
    return (smoothstep(0.28, 0.78, shaft) * 2.0 - 1.0) * exp(-far * 2.6) * smoothstep(0.02, 0.14, far) * u.dusk.w;
}

// The sky's gradient, the sun's glow and the haze over the horizon.
fn gradient(d: vec3<f32>) -> vec3<f32> {
    let e = max(d.y, 0.0);
    let h = 1.0 - e;
    let towards = h * h * h * h;
    var col = mix(u.zenith.rgb, u.horizon.rgb, towards);
    if (sunless()) {
        return col;
    }
    let mu = max(dot(d, u.sun.xyz), 0.0);
    // A wide glow and a tighter one round the sun, low ones spread along
    // the horizon.
    let wide = mu * mu * mu * mu;
    let tight = exp((mu - 1.0) * 60.0);
    col += u.glow.rgb * (wide * (0.25 + 0.75 * towards) + tight * u.sun_light.w);
    return col;
}

// The moon's disc at point `p` of the glass, lit on its sunward side,
// faint by earthshine elsewhere: drawn flat where it is on the glass.
fn moon(p: vec2<f32>) -> vec3<f32> {
    let o = (p - u.moon.xy) * u.moon.z;
    let off = dot(o, o);
    if (off >= 1.2) {
        return vec3<f32>(0.0);
    }
    let edge = u.frame.w * u.moon.z;
    let inside = 1.0 - smoothstep(1.0 - edge, 1.0 + edge, sqrt(off));
    let z = sqrt(max(1.0 - off, 0.0));
    // Its face lit where it turns to the sun, darker towards the limb.
    let lit = smoothstep(-0.05, 0.1, o.x * u.moon_phase.x + o.y * u.moon_phase.y - z * u.moon_phase.z);
    let face = textureSampleLevel(baked, baked_sampler, (MOON_AT + (o * 0.5 + 0.5) * MOON_SIDE) / BAKE_SIZE, 0.0).r;
    return u.moon_light.rgb * inside * (lit + u.moon_light.w) * face;
}

// The Milky Way at `d`: a band arching over from low on the left of the
// view, (-0.5, 0.05, 0.86), to high on its right, (0.4, 0.6, 0.7); its
// light and its own many faint stars baked (`fs_bake_galaxy`) along and
// across it at about a pixel of the frame to a texel, brightest low down
// towards its core.
const GALAXY_AXIS: vec3<f32> = vec3<f32>(-0.533, 0.769, -0.354);
const GALAXY_ALONG: vec3<f32> = vec3<f32>(0.84, 0.51, -0.15);
const GALAXY_AT: vec2<f32> = vec2<f32>(0.0, 768.0);
const GALAXY_SIZE: vec2<f32> = vec2<f32>(1024.0, 512.0);
// What the bake holds, radians along the band and across it.
const GALAXY_FROM: vec2<f32> = vec2<f32>(-0.65, -0.4);
const GALAXY_TO: vec2<f32> = vec2<f32>(0.95, 0.4);

fn galaxy(d: vec3<f32>) -> vec3<f32> {
    let at = vec2<f32>(dot(d, GALAXY_ALONG), dot(d, GALAXY_AXIS));
    var uv = (GALAXY_AT + (at - GALAXY_FROM) / (GALAXY_TO - GALAXY_FROM) * GALAXY_SIZE) / BAKE_SIZE;
    // Other tiles lie past the edge of its own, where there is none of it.
    uv.y = max(uv.y, (GALAXY_AT.y + 1.0) / BAKE_SIZE.y);
    let g = textureSampleLevel(baked, baked_sampler, uv, 0.0);
    let core = 1.0 + 1.5 * exp(-d.y * 5.0);
    let tint = mix(vec3<f32>(0.7, 0.78, 1.0), vec3<f32>(1.0, 0.9, 0.75), g.b * exp(-d.y * 3.0));
    return tint * (g.r * core * 0.085 + g.g) * smoothstep(0.0, 0.12, d.y);
}

// Snow falling outside: each flake has its place over the sea, metres off,
// so the near are large and quick across the glass and the far small and
// slow, hazed as the sea there is; they come down as the horizon lies,
// whichever way the ship rolls, and end where they meet the water. Each is a
// quad drawn over the frame (`porthole::FLAKES` of them).
struct Flake {
    @builtin(position) position: vec4<f32>,
    // From its middle, in its radii.
    @location(0) off: vec2<f32>,
    // Its colour, encoded, and how much it covers; how sharp it is.
    @location(1) @interpolate(flat) colour: vec4<f32>,
    @location(2) @interpolate(flat) sharp: f32,
    // What it is lumped by, no two alike.
    @location(3) @interpolate(flat) lump: f32,
};

@vertex
fn vs_flake(@builtin(vertex_index) index: u32, @builtin(instance_index) i: u32) -> Flake {
    let t = u.scene_look.w;
    let h = hash22(vec2<f32>(f32(i), 3.7));
    let g = hash22(vec2<f32>(11.3, f32(i)));
    // How far off: more of them the further, as more of the air is seen.
    let z = 0.9 + 35.0 * pow(h.x, 1.35);
    // What of the air is in view there, half its width and half its height,
    // which it crosses over and over; metres a second along and down, no two
    // alike, and swirling.
    let wide = z * u.optics.x * 1.12 + 0.4;
    let high = z * (u.optics.x * 1.12 + 0.12) + 0.4;
    let along = 2.0 + 1.1 * g.x;
    let down = 0.9 + 0.8 * g.y;
    // The wind comes in gusts, which reach the far ones later.
    let gust = 1.9 * sin(t * 0.53 + z * 0.13) + 0.5 * sin(t * 1.37 + z * 0.4);
    var at = vec3<f32>(
        (fract(h.y + (gust - along * t) / (2.0 * wide)) * 2.0 - 1.0) * wide,
        (fract(g.x * 7.31 + g.y - down * t / (2.0 * high)) * 2.0 - 1.0) * high,
        z,
    );
    at += vec3<f32>(sin(t * 1.3 + g.x * 40.0), 0.5 * cos(t * 1.7 + g.y * 40.0), 0.0) * 0.09;
    // Onto the level glass: `way` undone.
    let c = u.view.z;
    let s = u.view.w;
    let ahead = at.z * c + at.y * s;
    let q = vec2<f32>(at.x, at.y * c - at.z * s) / (ahead * u.optics.x);
    // Its radius there. None is drawn under a pixel wide, but fainter.
    let real = (0.012 + 0.013 * fract(g.y * 7.3)) / (ahead * u.optics.x);
    let least = 1.4 * u.frame.w;
    let size = max(real, least);
    let faint = min(real / least, 1.0);
    let far = smoothstep(4.0, 45.0, z);
    // Out of what is sharp close by the glass.
    let near = smoothstep(4.5, 1.2, z);
    let corner = (quad_corner(index) * 2.0 - 1.0) * 1.35;
    // Drawn out a little along the way it falls, the nearest most.
    let fall = normalize(vec2<f32>(-along, -down));
    let long = 1.0 + 0.9 * near;
    let put = q + (fall * corner.y * long + vec2<f32>(-fall.y, fall.x) * corner.x) * size;
    var out: Flake;
    out.off = corner;
    out.colour = vec4<f32>(
        // White before the dark sea, dull before the light sky.
        encode(mix(u.cloud_lit.rgb * mix(1.3, 0.95, smoothstep(-0.12, 0.3, at.y / z)), u.horizon.rgb * 1.08, 0.75 * far)).rgb,
        mix(0.95, 0.4, far) * mix(1.0, 0.42, near) * (0.45 + 0.55 * faint),
    );
    out.sharp = 0.25 - 0.55 * near;
    out.lump = g.x * 40.0;
    // Nothing of one that has met the sea, or is all past the rim.
    let shown = at.y > -u.optics.y && length(q) < 1.04 + 2.0 * size;
    let p = vec2<f32>(u.view.x * put.x - u.view.y * put.y, u.view.y * put.x + u.view.x * put.y);
    out.position = select(vec4<f32>(0.0), round_glass(p), shown);
    return out;
}

@fragment
fn fs_flake(in: Flake) -> @location(0) vec4<f32> {
    // A clump, not a ball.
    let lumps = 1.0 + 0.16 * sin(in.off.x * 4.3 + in.lump) + 0.16 * sin(in.off.y * 3.7 + in.lump * 1.7);
    let cover = 1.0 - smoothstep(in.sharp, 1.3, length(in.off) * lumps);
    return vec4<f32>(in.colour.rgb, in.colour.a * cover * inside(in.position.xy));
}

// The sky without what is sharp or quick in it, drawn ahead (`fs_heavens`):
// its light, and how much of a light behind its clouds and haze comes
// through (in a thunderstorm, how much of the lightning lights up). Its
// texels are the cloud strip's.
@group(0) @binding(5) var heavens: texture_2d<f32>;

// Where the heavens hold `d`.
fn in_heavens(d: vec3<f32>) -> vec2<f32> {
    // No nearer the strip's last row than its middle: past that is the coast.
    let row = min((1.0 - d.y * u.strip.z) * STRIP_ROWS, STRIP_ROWS - 0.5);
    return vec2<f32>((bearing(d) - u.strip.x) * u.strip.y + 0.5, row / HEAVENS_ROWS);
}

// The whole sky at `d`: the heavens, and in them the sun or the moon and the
// stars (`lights`; the sea glitters with them instead; the moon at `p` on
// the glass), the lightning and the lighthouse in the fog.
fn sky(d: vec3<f32>, lights: bool, p: vec2<f32>) -> vec3<f32> {
    let far = textureSampleLevel(heavens, baked_sampler, in_heavens(d), 0.0);
    var col = far.rgb;
    if (lights && (SUN || MOON || (stars_shown() && milky_way()))) {
        var light = vec3<f32>(0.0);
        if (SUN) {
            let sun = sun_disc(d);
            light += sun.rgb;
            col *= 1.0 - sun.a * far.a;
        }
        if (MOON) {
            light += moon(p);
        }
        // The stars are laid over it (`vs_star`).
        if (stars_shown() && milky_way()) {
            light += galaxy(d) * u.moon_phase.w;
        }
        col += light * far.a;
    }
    if (lightning_shown() && (EVENTS & 1u) != 0u) {
        col += lightning(bearing(d), d.y, lights) * far.a;
    }
    // (The sea's is its own, `beacon_on_sea`.)
    if (fog() && lights) {
        col += beacon(bearing(d), d.y);
    }
    return col;
}

// The heavens, a slice of them a frame, `u.scene_look.x` columns in: the
// gradient and the aurora behind the clouds, those lit from where the light
// is, and the haze. All of it moves too slowly to show the few frames
// between two drawings of a slice.
@fragment
fn fs_heavens(in: Varying) -> @location(0) vec4<f32> {
    let px = in.position.xy + vec2<f32>(u.scene_look.x, 0.0);
    let az = u.strip.x + (px.x / BAKE_SIZE.x - 0.5) / u.strip.y;
    let e = (1.0 - px.y / STRIP_ROWS) / u.strip.z;
    let flat_ = sqrt(1.0 - e * e);
    let d = vec3<f32>(sin(az) * flat_, e, cos(az) * flat_);
    var col = gradient(d);
    var low_sun = vec3<f32>(0.0);
    if (DUSK) {
        low_sun = dusk_sky(az, e);
        let mu = max(dot(d, u.sun.xyz), 0.0);
        let glow = u.glow.rgb * vec3<f32>(1.0, 0.72, 0.42) * (0.30 * pow(mu, 12.0) + 0.9 * exp((mu - 1.0) * 90.0));
        let shafts = rays(az, e);
        col = mix(col, (low_sun + glow) * (1.0 + 0.34 * shafts), u.dusk.x);
        col += u.glow.rgb * (0.30 * max(shafts, 0.0) * u.dusk.x);
    }
    if (high_latitude() && u.scene_look.y > 0.0) {
        col += aurora(az, e);
    }
    var c: vec4<f32>;
    if (TURNING) {
        c = turned(strip_at(px, u.strips.xy), strip_at(px, u.strips.zw), come(az, e));
    } else {
        c = strip_at(px, vec2<f32>(STRIP_ROW, 0.0));
    }
    if (c.x > 0.002) {
        // Baked with the light on them and in them; here its colour.
        var cloud = u.cloud_shade.rgb * c.z + u.cloud_lit.rgb * c.y;
        // Lit through near the sun or the moon, where the cloud is thin.
        if (!sunless()) {
            let mu = max(dot(d, u.light.xyz), 0.0);
            let near = mu * mu * mu * mu * mu * mu;
            var shines = u.light.w;
            if (TURNING) {
                shines *= u.bake.w;
            }
            cloud += u.cloud_lit.rgb * (0.12 * near + 1.1 * pow(near, 8.0)) * c.w * shines;
        }
        var far_off = u.horizon.rgb;
        if (DUSK) {
            // On fire from under, gold towards the sun, then crimson, and ashen
            // where its light has left them.
            let lit = caught(az, e);
            let down = smoothstep(0.05, -0.10, u.sun.y);
            let off = az - atan2(u.sun.x, u.sun.z);
            let side = exp(-off * off * 4.0);
            let gold = mix(vec3<f32>(0.80, 0.30, 0.20), vec3<f32>(1.45, 0.62, 0.14), side);
            let red = mix(vec3<f32>(1.10, 0.20, 0.05), vec3<f32>(0.95, 0.12, 0.14), u.dusk.z) * (0.62 + 0.6 * side);
            let fire = mix(gold, red, down);
            let ash = (vec3<f32>(0.10, 0.075, 0.14) + 0.30 * low_sun) * (0.35 + 0.65 * exp(-max(-u.sun.y, 0.0) * 9.0));
            // (Its relief deeper than by day, the light lying across it.)
            let burning = ash * (c.z + c.y * 0.5) + fire * (lit * (0.72 * c.y * sqrt(c.y) + 0.16 * down * c.z + 0.25 * c.w));
            cloud = mix(cloud, burning, u.dusk.x);
            far_off = mix(far_off, low_sun, u.dusk.x);
        }
        // Low clouds sink into the haze.
        cloud = mix(far_off, cloud, smoothstep(-0.01, 0.085, e));
        col = mix(col, cloud, c.x);
    }
    if (snow()) {
        // Sheets of snow hang from the clouds, blown aslant, and drift by.
        let t = u.scene_look.w;
        let sheet = smoothstep(0.34, 0.78, noise(vec2<f32>(az * 6.0 - e * 2.5 + t * 0.035, e * 1.7 + 5.0)));
        let streaks = noise(vec2<f32>(az * 46.0 - e * 21.0 + t * 0.22, e * 3.0));
        let hangs = sheet * (0.45 + 0.55 * streaks) * (1.0 - smoothstep(0.06, 0.55, e));
        col = mix(col, u.horizon.rgb * 1.06, 0.8 * hangs * u.bake.y);
    }
    // The haze thickens towards the horizon, to fog over everything.
    var haze = u.horizon.rgb;
    if (DUSK) {
        haze = mix(haze, low_sun, u.dusk.x);
        // At sunrise smoke lies on the sea, lit through.
        let smoke = exp(-e * 42.0) * (0.45 + 0.75 * noise(vec2<f32>(az * 9.0 - u.scene_look.w * 0.02, e * 34.0)));
        haze += vec3<f32>(0.20, 0.13, 0.08) * (smoke * u.dusk.x * (1.0 - u.dusk.y) * exp(-max(-u.sun.y, 0.0) * 12.0));
    }
    if (high_latitude() && DUSK) {
        // Ice in the air stands the sun's light up in a pillar.
        let off = (az - atan2(u.sun.x, u.sun.z)) / 0.016;
        let pillar = exp(-off * off - max(e - u.sun.y, 0.0) * 4.0) * u.dusk.x * smoothstep(-0.16, -0.02, u.sun.y);
        col += vec3<f32>(1.0, 0.45, 0.16) * (1.5 * pillar);
    }
    if (BANKS) {
        // Fog drifting past in banks, thicker and thinner.
        let bank = 0.86 + 0.28 * noise(vec2<f32>(az * 5.0 - u.rain.y * 0.08, e * 14.0));
        if (TURNING) {
            haze *= mix(1.0, bank, u.turn.w);
        } else {
            haze *= bank;
        }
    }
    // Rain and snow veil the cloud they fall from less than what is as far
    // off over the sea.
    var veil = select(1.0, 3.0, rain_shown() || snow());
    if (TURNING) {
        veil = u.cloud_lit.w;
    }
    let clear = 1.0 - exp(-e * u.optics.z * veil);
    let through = select(1.0 - c.x, 0.2 + 0.8 * c.x, lightning_shown());
    return vec4<f32>(mix(haze, col, clear), through * clear);
}

// The clouds baked in the strip that starts at row `strip.x`, `strip.y`
// columns on from texel `px` of the heavens: over a texel each way, which
// takes the bake's grain out of them.
fn strip_at(px: vec2<f32>, strip: vec2<f32>) -> vec4<f32> {
    let last = vec2<f32>(BAKE_SIZE.x, STRIP_ROWS) - 0.5;
    var c = vec4<f32>(0.0);
    for (var k = 0; k < 4; k++) {
        let to = vec2<f32>(f32(k & 1), f32(k >> 1u)) * 1.2 - 0.6 + vec2<f32>(strip.y, 0.0);
        let at = clamp(px + to, vec2<f32>(0.5), last) + vec2<f32>(0.0, strip.x);
        c += 0.25 * textureSampleLevel(baked, baked_sampler, at / BAKE_SIZE, 0.0);
    }
    return c;
}

// How far the next weather's sky has come at bearing `az`, elevation `e`, 0 to
// 1: up from the horizon, one side before the other, ragged.
fn come(az: f32, e: f32) -> f32 {
    let ragged = noise(vec2<f32>(az * 5.0, e * 8.0) + 3.0) * 0.7 + noise(vec2<f32>(az * 13.0, e * 21.0)) * 0.3;
    let late = clamp(0.66 * sqrt(max(e, 0.0) * u.strip.z) + 0.16 * (0.5 + 0.9 * u.turn.z * az) + 0.24 * (ragged - 0.2), 0.0, 1.0);
    let soft = u.turn.y;
    return smoothstep(0.0, 1.0, (u.turn.x * (1.0 + soft) - late) / soft);
}

// The clouds `a` of a weather going with those of the next, `b`, over them
// where it has come by `by`: the thin of the old go first and the thick of
// the new come first, so clouds shrink and swell and never show as ghosts.
fn turned(a: vec4<f32>, b: vec4<f32>, by: f32) -> vec4<f32> {
    let gone = by * 1.35;
    let to_come = (1.0 - by) * 1.35;
    let old = a.x * smoothstep(gone - 0.35, gone, a.x);
    let new_ = b.x * smoothstep(to_come - 0.35, to_come, b.x);
    let behind_ = old * (1.0 - new_);
    let cover_ = new_ + behind_;
    let share = select(by, new_ / max(cover_, 1e-4), cover_ > 1e-4);
    return vec4<f32>(cover_, mix(a.yzw, b.yzw, share));
}

// The aurora at bearing `az`, elevation `e`: curtains hanging from a wavy
// lower edge, rayed and folding, green below and red above.
fn aurora(az: f32, e: f32) -> vec3<f32> {
    let t = u.scene_look.w;
    let fold = az * 1.7 + 0.3 * sin(az * 3.0 + t * 0.07);
    let wave = sin(fold * 2.3 + t * 0.05);
    let above = e - 0.16 - 0.07 * wave;
    if (above < -0.02) {
        return vec3<f32>(0.0);
    }
    // Its rays: two sines of unrelated lengths, drifting apart.
    let rays = 0.65 + 0.2 * sin(fold * 41.0 + t * 0.3) + 0.15 * sin(fold * 97.0 - t * 0.23);
    let edge = smoothstep(-0.02, 0.01, above);
    // e to the -6 times as high.
    let fade = exp2(min(above * -8.65617, 0.0));
    // Brightest where the curtain hangs highest.
    let much = edge * fade * rays * (0.55 + 0.45 * wave) * u.scene_look.y;
    // Green, (0.15, 0.9, 0.45), and over it, where the green fades, twice
    // (0.6, 0.15, 0.4) of red; an eighth or so of both.
    return (vec3<f32>(0.162, 0.144, 0.15) - vec3<f32>(0.144, 0.036, 0.096) * fade) * much;
}

// The lighthouse in the fog, too far off to be seen itself: its two beams
// going round, opening as they go out and lost in the banks of fog they
// light; the glow of the fog about its lamp, and its glare as a beam comes
// round to the ship.
fn beacon(az: f32, e: f32) -> vec3<f32> {
    let off = vec2<f32>(az - u.beacon.x, e - 0.008);
    let side = u.beacon.y;
    let toward = u.beacon.w;
    let r = length(off);
    // Of the beam on this side of the lamp: how much it comes this way.
    let on = off.x * sign(side);
    let comes = select(-toward, toward, on > 0.0);
    let reach = abs(off.x) / (abs(side) + 0.04);
    let wide = 0.007 + abs(off.x) * (0.085 + 0.055 * comes);
    let across = off.y / wide;
    let beam = exp(-across * across - reach * (4.6 - 1.4 * comes)) * (1.0 + 0.45 * comes)
        * smoothstep(0.0, 0.035, abs(off.x)) * smoothstep(0.02, 0.35, abs(side)) * 0.013 / (wide + 0.006);
    let glare = glare_of(toward);
    let lamp = exp(-r * r / 0.00006) * (0.35 + 1.6 * glare);
    let halo = exp(-r * 34.0) * (0.16 + 0.55 * glare) + exp(-r * 9.0) * (0.045 + 0.13 * glare);
    var lit = halo + beam * 0.30;
    // The banks drifting by, near the lamp finer; none where there is no
    // light in them to see.
    if (lit * u.beacon.z > 2e-4) {
        let bank = noise(vec2<f32>(az * 6.0 - u.rain.y * 0.07, e * 17.0 + u.rain.y * 0.015));
        let wisp = noise(vec2<f32>(az * 17.0 - u.rain.y * 0.13, e * 45.0));
        lit *= 0.45 + 0.75 * bank + 0.35 * wisp;
    }
    return vec3<f32>(1.0, 0.90, 0.70) * (lamp + lit) * u.beacon.z;
}

// How a beam that points `toward` the ship by so much glares: its 14th power.
fn glare_of(toward: f32) -> f32 {
    let two = toward * toward;
    let four = two * two;
    return four * four * four * two;
}

// A lighthouse's light on the sea as it goes round: how much of it `at` right
// of and below its foot, radians, as the beam that comes this way points
// `side` to the right and `toward` the ship. From so low the strip it lights
// would be a line along the horizon till it passed: it is drawn as from
// higher up, so it swings over the water from the one side to the other.
fn beam_on_sea(at: vec2<f32>, side: f32, toward: f32) -> f32 {
    let way_ = normalize(vec2<f32>(side, 0.75 * toward + 0.02));
    let along = dot(at, way_);
    let across = (at.x * way_.y - at.y * way_.x) / (0.010 + 0.17 * max(along, 0.0));
    return exp(-across * across - 3.4 * abs(along)) * smoothstep(-0.02, 0.03, along) * smoothstep(0.02, 0.35, toward);
}

// Its light on the water, from which the waves send `reflects`: a broken
// path under the lamp, a sheen of the fog's, and the beams sweeping over it.
fn beacon_on_sea(reflects: vec3<f32>, down: f32) -> vec3<f32> {
    let off = bearing(reflects) - u.beacon.x;
    // It brightens as a beam comes round, and glares as it points here.
    let comes = u.beacon.w * u.beacon.w;
    let glare = glare_of(u.beacon.w) + 0.22 * comes * comes;
    let turned = select(-1.0, 1.0, u.beacon.w > 0.0);
    let swept = beam_on_sea(vec2<f32>(off, down), u.beacon.y * turned, abs(u.beacon.w))
        * (0.45 + 1.1 * wave_tile(vec2<f32>(off * 2.2, down * 21.0) + u.wave_shift.zw).w);
    let path = exp(-off * off * 420.0) * exp(-down * 11.0) * (0.10 + 0.42 * glare);
    let sheen = exp(-abs(off) * 5.0 - down * 16.0) * (0.03 + 0.08 * glare);
    return vec3<f32>(1.0, 0.88, 0.66) * (path + sheen + 0.24 * swept) * u.beacon.z;
}

// The lightning at bearing `az` and elevation (its sine) `e`: the flash
// lighting the cloud, and for the sea to throw back the brightest bolt, a
// line whose jags are lost in the waves. In the sky the bolts are laid over
// it (`vs_bolt`).
fn lightning(az: f32, e: f32, lit: bool) -> vec3<f32> {
    let off = abs(az - u.flash.z);
    var light = u.flash.y * exp(-off * 2.4);
    if (!lit && off < 0.06) {
        let down = smoothstep(u.flash.w, u.flash.w * 0.8, e);
        light += u.flash.x * down * (exp(-off / 0.0022) * 3.0 + exp(-off / 0.012) * 0.4);
    }
    return vec3<f32>(0.75, 0.8, 1.0) * light;
}

// The wave tile at `at` (tile units): its slope, foam's grain, height.
fn wave_tile(at: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(waves, repeating, at, 0.0);
}

// It for the sea `scale` tiles a metre, `reach` metres off: from its smaller
// copies once a pixel's footprint there steps over texels.
fn far_waves(at: vec2<f32>, scale: f32, reach: f32) -> vec4<f32> {
    let texels = reach * reach * u.optics.w * scale * ((TILE - 2.0) / 30.0 / SHARPER);
    return textureSampleLevel(waves, repeating, at, log2(max(texels, 1.0)));
}
// The footprint is long but narrow: how much less than its length to go by.
const SHARPER: f32 = 2.0;

// The sea at a pixel, all but the sky it reflects: which way it reflects,
// how much (Fresnel), the water under it, what lies over it (glitter, the
// wake's glow), how much foam covers it and how much haze.
struct Sea {
    reflects: vec3<f32>,
    fresnel: f32,
    body: vec3<f32>,
    over: vec3<f32>,
    foam: f32,
    haze: f32,
    // How much of what it reflects is strewn over the whole sky's height,
    // by waves too small to draw.
    strewn: f32,
};

// How far off the sea ends, in metres, seen from the eye's 4 m over it.
const SEA_ENDS: f32 = 7100.0;

// How far the next weather's sea has come towards `d`, 0 to 1: the ship sails
// into it, so it is there on the horizon ahead (to the right) first, comes
// nearer and passes, and has the water under the glass astern last.
fn sea_come(d: vec3<f32>) -> f32 {
    const SOFT: f32 = 0.35;
    let late = 0.85 * sqrt(max(-d.y, 0.0)) + 0.15 - 0.25 * d.x;
    return smoothstep(0.0, 1.0, (u.next_sea.w * (1.05 + SOFT) - late) / SOFT);
}

// How far over the horizon the seas on it stand towards `d`, a sine: a rough
// sea's far crests heave up against the sky (`water.w`, the highest). They are
// the swell's own, of the same tile as the water's: a row some way off and two
// far off, half a wave apart, whichever stands highest. So they run as waves
// do, and as the ship sails the near ones fall astern faster than the far.
fn lumps(d: vec3<f32>) -> f32 {
    let far = d.xz * (260.0 * u.waves.z) + u.wave_shift.xy;
    let near = crest_at(d.xz * (110.0 * u.waves.z) + u.wave_shift.xy);
    let high = max(near, 0.9 * max(crest_at(far), crest_at(far + vec2<f32>(0.37, 0.167))));
    var most = u.water.w;
    if (TURNING) {
        most = mix(u.heaves.x, u.heaves.y, sea_come(vec3<f32>(d.x, 0.0, d.z)));
    }
    return most * smoothstep(0.2, 0.68, high);
}

// (Of a much smaller copy of the tile: rounded, without the chop's tips.)
fn crest_at(at: vec2<f32>) -> f32 {
    return textureSampleLevel(waves, repeating, at, 3.5).w;
}

// The sea at `d` (looking down): its waves, glitter where they catch the
// sun or the moon, whitecaps and the wash along the hull, the water under
// them, and the haze between.
fn sea(towards: vec3<f32>) -> Sea {
    var d = towards;
    if (heaving() && ZONE <= FAR && d.y > -FAR_DOWN) {
        // Seen as much lower as the seas there stand over the horizon, less
        // and less nearer by.
        d.y = min(d.y - lumps(d) * exp(min(d.y, 0.0) * 28.0), -1e-4);
    }
    let down = -d.y;
    let reach = u.optics.y / max(down, 1e-4);
    // Of the great seas, as in a drop, halfway up one.
    return water_at(d, d.xz * reach, reach, vec2<f32>(0.0), select(0.0, 0.5, towering()));
}

// The water met along `d`, `at` metres along and out from the ship, `reach`
// off; on a great sea that slopes by `lean` there, `crest` of the way up it.
fn water_at(d: vec3<f32>, at: vec2<f32>, reach: f32, lean: vec2<f32>, crest: f32) -> Sea {
    // Two layers of the tile, the swell and the chop across it; each fades
    // flat where a pixel's footprint on the sea (which grows with the
    // square of the distance, looking along it) outgrows its waves, before
    // they would shimmer.
    let big = far_waves(at * u.waves.z + u.wave_shift.xy, u.waves.z, reach);
    let small = far_waves(rotate(at, 0.9) * u.waves.w + u.wave_shift.zw, u.waves.w, reach);
    let footprint = -reach * reach * u.optics.w;
    let far_big = exp(footprint * u.waves.z);
    let far_small = exp(footprint * u.waves.w);
    // How steep the swell and the chop are, and where they break.
    var steep = vec3<f32>(u.waves.xy, u.foam.w);
    if (TURNING) {
        steep = mix(steep, u.next_sea.xyz, sea_come(d));
    }
    let slope = big.xy * (steep.x * far_big) + rotate(small.xy, -0.9) * (steep.y * far_small) + lean;
    let n = normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
    var out: Sea;
    out.reflects = reflect(d, n);
    out.reflects.y = abs(out.reflects.y);
    // The waves too small to draw still tilt: of a rough sea far off, the
    // faces seen are those turned to the eye, which reflect the sky some way
    // up, and less of it. So it ends in a line under the paler sky.
    var lost = steep.x * (1.0 - far_big) + steep.y * (1.0 - far_small);
    // But the swell runs in sets, which show long after its waves do not: bands
    // of rougher water and smoother, and the whitecaps in patches on them.
    var far_foam = 0.0;
    if (ZONE <= FAR && !calm() && !towering()) {
        let sets = far_waves(at * u.sets.z + u.sets.xy, u.sets.z, reach).w;
        var shown = exp(footprint * u.sets.z) * (1.0 - far_big);
        if (TURNING) {
            // (A hurricane has none.)
            shown *= u.heaves.z;
        }
        lost *= 1.0 + shown * (1.6 * sets - 0.8);
        far_foam = 0.3 * shown * smoothstep(0.0, 0.5, 1.6 * sets - steep.z);
    }
    out.reflects.y += 0.7 * lost;
    out.strewn = 0.85 * min(lost * 5.0, 1.0);
    let cos_v = clamp(dot(-d, n) + 0.4 * lost, 0.0, 1.0);
    let f = 1.0 - cos_v;
    let f2 = f * f;
    out.fresnel = 0.02 + 0.98 * f2 * f2 * f;
    // The water lighter on faces turned to the eye, and where the light
    // comes through a crest.
    out.body = u.water.rgb * (0.5 + 0.6 * cos_v + 0.9 * big.w * far_big);
    if (towering()) {
        // Dark in the hollows; the light green through the top of a sea.
        out.body = out.body * stood(1.0, 0.35 + 0.8 * crest)
            + u.cloud_lit.rgb * vec3<f32>(0.03, 0.15, 0.13) * stood(0.0, crest * crest * crest * (0.3 + 0.9 * big.w));
        // And less of the sky in them.
        out.fresnel *= stood(1.0, 0.45 + 0.55 * crest);
    }
    // Glitter: the light's highlight, rougher further off, where the sea's
    // many small slopes blur it into a path.
    out.over = vec3<f32>(0.0);
    if (!pathless()) {
        let h = normalize(u.light.xyz - d);
        let smooth_by = u.glint.w / (1.0 + reach * 0.01);
        out.over = u.glint.rgb * pow(max(dot(n, h), 0.0), smooth_by) * sqrt(smooth_by) * 0.08;
    }
    // Whitecaps where the swell and the chop pile up past breaking.
    var foam = 0.0;
    if (!calm()) {
        let crest = big.w * far_big + small.w * far_small * 0.6;
        foam = smoothstep(0.0, 0.12, crest - steep.z) * (0.4 + 0.6 * small.z);
    }
    if (gale() && !towering()) {
        // Foam blown into long streaks down the wind, over the backs of
        // the waves; lost in the mist as it comes over them.
        var clear = 1.0 - smoothstep(0.2, 0.5, u.mist.w);
        if (TURNING) {
            clear = u.green.w;
        }
        // Nor any so far off that the foam fades out.
        if (clear * far_big > 0.06) {
            let streak = wave_tile(at * vec2<f32>(0.08, 0.6) * u.waves.w + u.wave_shift.zw * 0.3);
            foam = max(foam, smoothstep(0.62, 0.8, streak.w) * smoothstep(0.3, 0.7, big.w) * 0.7 * clear);
        }
    }
    out.foam = foam * far_big + far_foam;
    if (towering()) {
        // Breaking along the top, tumbling down the face in rags, and left
        // behind in a lace drawn out down the wind.
        let torn = wave_tile(at * vec2<f32>(0.016, 0.050) + u.wave_shift.zw * vec2<f32>(0.5, 1.0));
        let lace = 0.45 * torn.z + 0.30 * small.z + 0.35 * small.w;
        let breaks = smoothstep(0.64, 0.88, crest + 0.50 * (torn.w - 0.5));
        let trails = smoothstep(0.52, 0.78, torn.w) * smoothstep(0.35, 0.75, lace) * 0.55;
        out.foam = stood(out.foam, max(breaks * (0.35 + 0.65 * smoothstep(0.15, 0.6, lace)), trails));
    }
    // The wash along the hull: water churned white in streaks streaming
    // past, and on a clear night glowing where it is broken.
    var hull = select(smoothstep(16.0, 5.0, reach), 0.0, towering() || ZONE == FAR || ZONE == MIDDLE);
    if (TURNING) {
        hull *= u.cloud_shade.w;
    }
    var lit = 0.0;
    if (hull > 0.0) {
        let churn = wave_tile(at * vec2<f32>(0.10, 0.5) + u.wave_shift.xy * vec2<f32>(12.0, 0.0));
        let wash = hull * smoothstep(0.5, 0.85, churn.z) * smoothstep(0.3, 0.7, churn.w);
        out.foam = 1.0 - (1.0 - out.foam) * (1.0 - 0.55 * wash);
        if (glowing()) {
            lit += wash * 0.6;
        }
    }
    if (glowing()) {
        // Lit from within where it is stirred: along the crests of the
        // chop, and in clouds under them, dying away into the distance.
        let stirred = smoothstep(0.36, 0.66, small.w) * (0.25 + 0.75 * small.z) + 0.16 * smoothstep(0.25, 0.7, big.w);
        lit += stirred * exp(-reach * 0.020) * far_small * 0.7;
        out.over += vec3<f32>(0.02, 0.44, 0.62) * stood(0.0, lit);
    }
    // The sea ends where it curves away, short of where the haze hides it on
    // a clear day; its edge is soft over a pixel or two.
    let edge = clamp(reach * u.optics.w * (0.8 / 30.0) - 0.5, 0.0, 1.0);
    out.haze = 1.0 - exp(-min(reach, SEA_ENDS) * u.horizon.w - 1.9 * edge);
    return out;
}

// The sea finished over `reflected`, the sky it reflects.
fn sea_over(s: Sea, reflected: vec3<f32>) -> vec3<f32> {
    let sky_over = mix(u.horizon.rgb, u.zenith.rgb, 0.45);
    var col = mix(s.body, mix(reflected, sky_over, s.strewn), s.fresnel) + s.over;
    col = mix(col, u.foam.rgb * select(1.0, stood(1.0, 1.35), towering()), s.foam);
    return mix(col, u.horizon.rgb, s.haze);
}

// The window's edge, laid over all that is seen through it: a thin bright
// bevel on it, right at the edge of the round panel, and darkening into the
// thick glass towards it; black past it. A ring of quads (`porthole::RING`),
// so no pixel further in pays for it.
@vertex
fn vs_rim(@builtin(vertex_index) index: u32, @builtin(instance_index) i: u32) -> Varying {
    return Varying(round_glass(ring(index, i, 0.86, 1.05)));
}

@fragment
fn fs_rim(in: Varying) -> @location(0) vec4<f32> {
    let p = field_position(in.position.xy, u.frame);
    let r = length(p);
    let pixel = u.frame.w;
    let shown = 1.0 - smoothstep(1.0 - 2.5 * pixel, 1.0, r);
    let thick = smoothstep(0.86, 1.0, r);
    let b = (r - 0.992) / 0.004;
    // What the thick glass takes, as it is once encoded; the bevel over it.
    let dark = 1.0 - pow(1.0 - 0.32 * thick, 0.42);
    let bevel = 0.2 * exp(-b * b);
    let cover = mix(1.0, dark + bevel - dark * bevel, shown);
    if (snow()) {
        // Snow lies on the ledge at the foot of the glass, heaped unevenly.
        let heap = noise(vec2<f32>(p.x * 7.0, 2.0)) * 0.7 + noise(vec2<f32>(p.x * 23.0, 9.0)) * 0.3;
        let high = u.bake.y * 0.125 * smoothstep(0.35, 0.95, -p.y) * (0.35 + heap);
        let deep = 1.0 - r;
        let lies = smoothstep(high, high - 5.0 * pixel - 0.15 * high, deep) * smoothstep(0.0, 0.01, high);
        // Lit along its top, blue in its shade below.
        let lit = u.cloud_lit.rgb * mix(vec3<f32>(0.62, 0.7, 0.82), vec3<f32>(1.2), smoothstep(0.2, 1.0, deep / max(high, 1e-3)));
        let white = encode(lit).rgb * lies * (1.0 - cover);
        let all = 1.0 - (1.0 - lies) * (1.0 - cover);
        return vec4<f32>((white + vec3<f32>(0.85 * bevel * shown)) / max(all, 1e-4), all);
    }
    return vec4<f32>(vec3<f32>(0.85 * bevel * shown) / max(cover, 1e-4), cover);
}

// The corner `index` of quad `i` of a ring of them round the glass's middle,
// from `inner` to `outer` at the least.
const RING: f32 = 64.0;
fn ring(index: u32, i: u32, inner: f32, outer: f32) -> vec2<f32> {
    let side = quad_corner(index);
    let half = 0.5 * TAU / RING;
    let a = (f32(i) + side.x) * 2.0 * half;
    return vec2<f32>(cos(a), sin(a)) * mix(inner, outer / cos(half), side.y);
}

// Whether a pixel is on the glass, or under the ring round it: 1 or 0.
fn inside(position: vec2<f32>) -> f32 {
    let p = field_position(position, u.frame);
    return step(dot(p, p), 1.05);
}

fn round_glass(p: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(p * u.frame.z / u.frame.xy, 0.0, 1.0);
}

// How high on the level glass the view goes down by `down`, a sine.
fn strip_at_down(down: f32) -> f32 {
    let t = -down / sqrt(1.0 - down * down);
    let k = u.view.w / u.view.z;
    return (t - k) / ((1.0 + t * k) * u.optics.x);
}

// The sea and the sky are drawn apart, each by a shader with nothing of the
// other in it: the glass's ring, what is past the horizon held back to it;
// open in the middle where the mist is solid. The sea first, a little over
// the line, and the sky over it, so no pixel is missed between them; likewise
// the sea's strips (`ZONE`).
fn part(index: u32, i: u32, sea: bool) -> View {
    // The ring of quads `i` is in, and where the corner is in it: all of the
    // glass the bevel leaves as it is, then the bevel in steps.
    let side = quad_corner(index);
    let out_ = i / RING_QUADS + u32(side.y);
    let half = 0.5 * TAU / f32(RING_QUADS);
    let a = (f32(i % RING_QUADS) + side.x) * 2.0 * half;
    let radius = select(BEVEL + (1.0032 - BEVEL) * (f32(out_) - 1.0) / 3.0, 0.0, out_ == 0u);
    var q = level(vec2<f32>(cos(a), sin(a)) * max(radius, u.mist_edge.w - 0.02) / cos(half));
    // Nor any under a wave, where its water lets nothing through.
    q.y = max(q.y, u.green.x - SOLID_DOWN);
    let horizon = -u.view.w / (u.view.z * u.optics.x);
    // The sea as far over it as its crests stand there, and as the bevel shows
    // it higher at the rim.
    var line = horizon + select(0.0, max(-horizon, 0.0) * 0.05 + 2.0 * u.frame.w + u.water.w * 1.4 / u.optics.x, sea);
    if (ZONE == MIDDLE) {
        line = strip_at_down(FAR_DOWN) + 2.0 * u.frame.w;
    } else if (ZONE == NEAR) {
        line = strip_at_down(NEAR_DOWN) + 2.0 * u.frame.w;
    }
    if (sea && (ZONE == FAR || ZONE == MIDDLE)) {
        // No lower than the next strip begins.
        let low = strip_at_down(select(NEAR_DOWN, FAR_DOWN, ZONE == FAR));
        if (q.y < low) {
            let reach = sqrt(max(dot(q, q) - low * low, 0.0));
            q = vec2<f32>(select(-reach, reach, q.x > 0.0), low);
        }
    }
    if ((q.y > line) == sea) {
        // To where its circle meets the horizon, so the two parts leave no
        // gap between them at the rim.
        let reach = sqrt(max(dot(q, q) - line * line, 0.0));
        q = vec2<f32>(select(-reach, reach, q.x > 0.0), line);
    }
    let p = unlevel(q);
    var bends = 0.05;
    if (TURNING && sea) {
        // (But not a hurricane's sheet of seas.)
        bends *= u.heaves.z;
    }
    let bent = p * (1.0 + bends * smoothstep(BEVEL, 1.0, length(p)));
    var at = round_glass(p);
    if (towering() && !sea) {
        // Behind the great seas, which are drawn first.
        at.z = 1.0;
    }
    return View(at, bent, way(bent));
}

// Where the bevel begins, which bends the view a little outwards at the edge.
const BEVEL: f32 = 0.88;
const RING_QUADS: u32 = 32u;

// The sea or the sky at a pixel: the point of the glass it is seen through, as
// the bevel bends it, and the way out there, but for its length (`way`). Both
// are worked out at the corners of the quads, for no pixel to pay for it.
struct View {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(linear) bent: vec2<f32>,
    @location(1) @interpolate(linear) out_: vec3<f32>,
};

@vertex
fn vs_sea(@builtin(vertex_index) index: u32, @builtin(instance_index) i: u32) -> View {
    return part(index, i, true);
}

@vertex
fn vs_sky(@builtin(vertex_index) index: u32, @builtin(instance_index) i: u32) -> View {
    return part(index, i, false);
}

@fragment
fn fs_sea(in: View) -> @location(0) vec4<f32> {
    return seen(in, normalize(in.out_), SEA);
}

@fragment
fn fs_sky(in: View) -> @location(0) vec4<f32> {
    let d = normalize(in.out_);
    if (heaving()) {
        // The sea's crests against it.
        if (d.y < u.water.w && d.y < lumps(d)) {
            discard;
        }
    }
    return seen(in, d, SKY);
}

// The wave tile, below the strip: once a visit.
@fragment
fn fs_bake_waves(in: Varying) -> @location(0) vec4<f32> {
    return bake_waves((in.position.xy - vec2<f32>(0.0, STRIP_ROWS) - 1.0) / (TILE - 2.0));
}

// The mist's billows, once: soft heaps of it at every size, wound into each
// other, about 0..1.
@fragment
fn fs_bake_mist(in: Varying) -> @location(0) vec4<f32> {
    return vec4<f32>(bake_billows((in.position.xy - MIST_AT - 1.0) / (TILE - 2.0)), 0.0, 0.0, 1.0);
}

fn bake_billows(q: vec2<f32>) -> f32 {
    let wind = vec2<f32>(tile_noise(q, 3.0), tile_noise(q + 0.41, 3.0)) - 0.5;
    let p = q + wind * 0.22;
    let v = 0.46 * tile_noise(p, 3.0) + 0.27 * tile_noise(p + 0.17, 6.0)
        + 0.15 * tile_noise(p + 0.63, 12.0) + 0.08 * tile_noise(p + 0.29, 24.0) + 0.04 * tile_noise(p + 0.83, 48.0);
    return smoothstep(0.24, 0.76, v);
}

// The moon's face, once: its brightness at a point of the disc, the maria
// darker, a scatter of craters, darker towards the limb.
@fragment
fn fs_bake_moon(in: Varying) -> @location(0) vec4<f32> {
    let o = (in.position.xy - MOON_AT) / MOON_SIDE * 2.0 - 1.0;
    let z = sqrt(max(1.0 - dot(o, o), 0.0));
    // The maria: large dark seas, mostly over the upper left as seen.
    let seas = noise(o * 2.3 + 3.1) * 0.65 + noise(o * 5.0 + 1.7) * 0.35;
    var face = 1.0 - 0.5 * smoothstep(0.45, 0.58, seas + 0.15 * (o.y - o.x));
    // Craters, smaller and many in cells: a bright rim round a darker floor.
    for (var k = 0; k < 2; k++) {
        let scale = select(7.0, 15.0, k == 1);
        let q = o * scale;
        let cell = floor(q);
        let h = hash22(cell + f32(k) * 17.0);
        let at = cell + 0.25 + 0.5 * h;
        let r = length(q - at) / (0.18 + 0.2 * h.y);
        if (h.x > 0.55) {
            face *= 1.0 - 0.18 * smoothstep(0.9, 0.5, r) + 0.15 * exp(-(r - 1.0) * (r - 1.0) * 30.0);
        }
    }
    // Fine grain.
    face *= 0.96 + 0.04 * noise(o * 24.0);
    return vec4<f32>(face * (0.75 + 0.25 * z), 0.0, 0.0, 1.0);
}

// Six octaves of value noise, about 0..1.
fn fbm6(p: vec2<f32>) -> f32 {
    var v = 0.0;
    var amp = 0.5;
    var q = p;
    for (var i = 0; i < 6; i++) {
        v += amp * noise(q);
        q = q * 2.03 + vec2<f32>(1.7, 9.2);
        amp *= 0.5;
    }
    return v / 0.984;
}

// One layer of stars in cells of `cell` texels: one star in each, where
// its chance comes up, mostly faint, a texel or so across.
fn star_layer(px: vec2<f32>, cell: f32, chance: f32, seed: f32) -> f32 {
    let c = floor(px / cell);
    let h = hash22(c + seed);
    let at = (c + 0.2 + 0.6 * h) * cell;
    let r = px - at;
    let here = step(1.0 - chance, fract(h.x * 13.7 + h.y * 7.1));
    let bright = pow(fract(h.y * 31.3 + h.x * 3.1), 8.0);
    return here * (0.04 + 1.4 * bright) * exp(-dot(r, r) / 0.45);
}

// The Milky Way, once and kept, so as dear as it likes: its glow (without
// its core's), its own stars, and how much of its middle is there. Its
// middle wanders, wider towards its low end; star clouds in it, warped;
// dark lanes of dust drawn out along it and fine wisps across them; the
// great rift down its middle, the far end split; and its stars, crowded
// where it is bright and thinning where the dust is.
@fragment
fn fs_bake_galaxy(in: Varying) -> @location(0) vec4<f32> {
    let px = in.position.xy - GALAXY_AT;
    let a = GALAXY_FROM + px / GALAXY_SIZE * (GALAXY_TO - GALAXY_FROM);
    let warp = vec2<f32>(fbm6(a * 7.0), fbm6(a * 7.0 + 5.2)) - 0.5;
    let w = a + warp * vec2<f32>(0.05, 0.02);
    let along = w.x * 2.0;
    let off = w.y - 0.02 * (fbm6(vec2<f32>(w.x * 4.0, 4.0)) - 0.5);
    let width = 0.13 + 0.08 * smoothstep(0.25, -0.75, w.x) + 0.06 * (fbm6(vec2<f32>(w.x * 5.0, 2.0)) - 0.5);
    let x = off / width;
    let band = exp(-x * x);
    let middle = exp(-x * x * 2.5);
    // Star clouds: bright knots on a mottled glow.
    let k = fbm6(vec2<f32>(w.x * 9.0, off * 18.0) + 3.0);
    let knots = smoothstep(0.3, 0.75, k) * (0.7 + 0.6 * fbm6(vec2<f32>(w.x * 40.0, off * 60.0)));
    // Dust: lanes along it, finer wisps, both ridged.
    let lane = 1.0 - abs(2.0 * fbm6(vec2<f32>(w.x * 5.0 + off * 1.5, off * 16.0 + 7.0)) - 1.0);
    let wisp = 1.0 - abs(2.0 * fbm6(vec2<f32>(w.x * 16.0 - off * 3.0, off * 45.0 + 2.0)) - 1.0);
    let dust = (1.0 - 0.75 * smoothstep(0.6, 0.93, lane) * middle) * (1.0 - 0.45 * smoothstep(0.7, 0.95, wisp) * band);
    let rx = x - 0.5 * (fbm6(vec2<f32>(along * 3.0, 1.0)) - 0.35);
    let rift = 1.0 - 0.8 * exp(-rx * rx * (6.0 + 10.0 * fbm6(vec2<f32>(along * 8.0, 5.0)))) * smoothstep(-0.6, 0.2, along);
    let glow = (0.4 * band + 0.6 * middle) * (0.35 + 1.5 * knots) * dust * rift;
    // Its stars, by the texel: crowded in the bright, thin in the dark.
    let crowd = clamp(band * dust * rift * (0.4 + 1.2 * knots), 0.0, 1.0);
    var stars = star_layer(px, 2.0, 0.55 * crowd, 0.0);
    stars += star_layer(px, 3.0, 0.6 * crowd, 17.0);
    stars += star_layer(px, 5.0, 0.5 * crowd + 0.05 * band, 41.0);
    stars += star_layer(px, 9.0, 0.35 * band, 73.0) * 1.5;
    return vec4<f32>(glow, stars * 0.55, middle, 1.0);
}

// Value noise repeating every `n` cells over the tile.
fn tile_noise(q: vec2<f32>, n: f32) -> f32 {
    let x = q * n;
    let i = floor(x);
    let f = fract(x);
    let w = f * f * (3.0 - 2.0 * f);
    let a = hash21(i - n * floor(i / n));
    let i1 = i + vec2<f32>(1.0, 0.0);
    let i2 = i + vec2<f32>(0.0, 1.0);
    let i3 = i + vec2<f32>(1.0, 1.0);
    let b = hash21(i1 - n * floor(i1 / n));
    let c = hash21(i2 - n * floor(i2 / n));
    let d = hash21(i3 - n * floor(i3 / n));
    return mix(mix(a, b, w.x), mix(c, d, w.x), w.y);
}

// One train of waves at phase `theta`: rounded crests and broad troughs,
// the slope smooth over the crest.
fn train(theta: f32) -> f32 {
    return exp(1.8 * (sin(theta) - 1.0));
}

// The waves' height at `q` on the tile, about 0..1: four trains running
// different ways, each rising and falling in groups across the tile, their
// crests bent, broken by noise. Every wave vector is whole so the tile
// repeats.
fn wave_height(q: vec2<f32>) -> f32 {
    let warp = vec2<f32>(tile_noise(q, 3.0), tile_noise(q + 0.37, 3.0)) - 0.5;
    let p = q + warp * 0.32;
    let tau = 6.2831853;
    var h = 0.36 * train(tau * dot(p, vec2<f32>(3.0, 1.0))) * (0.35 + 0.9 * tile_noise(q + 0.11, 2.0));
    h += 0.26 * train(tau * dot(p, vec2<f32>(2.0, -3.0)) + 1.7) * (0.35 + 0.9 * tile_noise(q + 0.53, 2.0));
    h += 0.16 * train(tau * dot(p, vec2<f32>(5.0, 2.0)) + 4.1) * (0.3 + 0.9 * tile_noise(q + 0.71, 3.0));
    h += 0.1 * train(tau * dot(p, vec2<f32>(-1.0, 6.0)) + 2.3) * (0.3 + 0.9 * tile_noise(q + 0.29, 3.0));
    h += 0.2 * tile_noise(q, 8.0) + 0.1 * tile_noise(q, 16.0) + 0.05 * tile_noise(q, 32.0);
    return h;
}

// The wave tile at `q`: the height's slope (an eighth of it, so the
// steepest are about 1), a grain for foam, the height.
fn bake_waves(q: vec2<f32>) -> vec4<f32> {
    let e = 1.0 / (TILE - 2.0);
    let h = wave_height(q);
    let dx = (wave_height(q + vec2<f32>(e, 0.0)) - wave_height(q - vec2<f32>(e, 0.0))) / (16.0 * e);
    let dy = (wave_height(q + vec2<f32>(0.0, e)) - wave_height(q - vec2<f32>(0.0, e))) / (16.0 * e);
    let grain = tile_noise(q + 0.5, 64.0);
    return vec4<f32>(dx, dy, grain, h);
}

// A drop on the glass at `p`: how far it bends the view (a bead shows the
// scene behind it small and upside down), and how it shades and catches the
// light: its rim darker, a highlight at its top left.
struct Drop {
    bend: vec2<f32>,
    shade: f32,
    shine: f32,
};

// The drop `drop` (its middle, radius and the thinning trail it has left
// above it) over `p`; no shade (0) outside it.
fn drop_at(p: vec2<f32>, drop: vec4<f32>) -> Drop {
    let q = p - drop.xy;
    // (Its trail is back along the way it ran.)
    let trail = vec2<f32>(-u.sets.w, 1.0) * drop.w;
    let along = clamp(dot(q, trail) / max(dot(trail, trail), 1e-8), 0.0, 1.0) * step(1e-4, drop.w);
    let w = drop.z * (1.0 - 0.65 * along);
    let off = q - along * trail;
    let dist = length(off);
    if (dist >= w) {
        return Drop(vec2<f32>(0.0), 0.0, 0.0);
    }
    let n = off / w;
    let cover = smoothstep(w, w - 1.5 * u.frame.w, dist);
    let lens = mix(5.0, 1.5, along);
    let rim = smoothstep(0.55, 1.0, dot(n, n));
    let spot = n - vec2<f32>(-0.35, 0.4);
    return Drop(
        -(n * w * lens + off) * cover,
        1.0 - 0.45 * rim * cover,
        exp(-dot(spot, spot) * 25.0) * cover * (1.0 - along),
    );
}

// Rain falling outside: thin slanted streaks, fast, one here and there in a
// grid that falls with them; each a quad laid over the frame
// (`porthole::STREAKS` cells of the grid).
struct Streak {
    @builtin(position) position: vec4<f32>,
    // Across it, -1 to 1.
    @location(0) across: f32,
};

const RAIN_GRID: vec2<f32> = vec2<f32>(160.0, 5.0);
const RAIN_COLUMNS: u32 = 338u;

@vertex
fn vs_rain(@builtin(vertex_index) index: u32, @builtin(instance_index) instance: u32) -> Streak {
    let fallen = u.rain.y * 9.0;
    let cell = vec2<f32>(f32(instance % RAIN_COLUMNS) - 169.0, floor(fallen - 5.3) + f32(instance / RAIN_COLUMNS));
    let h = hash21(vec2<f32>(cell.x, cell.y - 200.0 * floor(cell.y / 200.0)));
    let side = quad_corner(index);
    let q = (cell + side - vec2<f32>(0.0, fallen)) / RAIN_GRID;
    let p = vec2<f32>(u.rain.z * q.x - u.rain.w * q.y, u.rain.w * q.x + u.rain.z * q.y);
    // Nor any past the rim, or behind green water.
    let shown = h >= 1.0 - 0.06 * u.rain.x && dot(p, p) < 1.5 && p.y > u.green.x - 0.5;
    var out: Streak;
    out.across = side.x * 2.0 - 1.0;
    out.position = select(vec4<f32>(0.0), vec4<f32>(p * u.frame.z / u.frame.xy, 0.0, 1.0), shown);
    return out;
}

@fragment
fn fs_rain(in: Streak) -> @location(0) vec4<f32> {
    let across = 1.0 - abs(in.across);
    return vec4<f32>(encode(u.cloud_lit.rgb * 1.3).rgb, 0.2 * across * across * inside(in.position.xy));
}

// The great seas (`porthole::Ride`): a sheet of them out from the ship to the
// horizon, `SWELL_ROWS` quads out and `SWELL_COLUMNS` across, laid from the
// furthest to the nearest, so each hill hides what is behind it.
struct Swell {
    @builtin(position) position: vec4<f32>,
    // From the eye, metres.
    @location(0) at: vec3<f32>,
    // How it slopes, along and out, and how near a crest it is.
    @location(1) lean: vec3<f32>,
};

const SWELL_ROWS: u32 = 96u;
const SWELL_COLUMNS: u32 = 28u;

// How high they stand `x` along from the ship and `z` out, of their height, as
// she sails into them or out of them (`porthole::Ride::stands`).
fn stands(x: f32, z: f32) -> f32 {
    let late = 0.7 * 30.0 / (30.0 + z) + 0.3 * clamp(0.5 - 0.6 * x / (z + 15.0), 0.0, 1.0);
    let much = select(1.0 - u.heaves.z, u.heaves.z, u.heaves.w > 0.5);
    let come = smoothstep(0.0, 1.0, (much * 1.5 - late) / 0.5);
    return select(1.0 - come, come, u.heaves.w > 0.5);
}

@vertex
fn vs_swell(@builtin(vertex_index) index: u32, @builtin(instance_index) nth: u32) -> Swell {
    // The nearest first, so what they hide is not drawn.
    let i = SWELL_ROWS * SWELL_COLUMNS - 1u - nth;
    let hidden = (u.hidden[i / 128u][(i / 32u) % 4u] >> (i % 32u)) & 1u;
    if (hidden == 1u) {
        var nothing: Swell;
        return nothing;
    }
    let side = quad_corner(index);
    let row = f32(SWELL_ROWS - i / SWELL_COLUMNS) - side.y;
    let across = (f32(i % SWELL_COLUMNS) + side.x) / f32(SWELL_COLUMNS) * 2.0 - 1.0;
    // Each row a twelfth further than the last, to 6 km; the first at the
    // hull, for when she leans over it.
    let z = select(2.0 * exp(row / 12.0), 0.2, row < 0.5);
    let x = across * (z * 0.78 + 2.5);
    var height = 0.0;
    var highest = 0.0;
    var lean = vec2<f32>(0.0);
    for (var k = 0; k < 5; k++) {
        let s = u.swell[k];
        let phase = s.x * x + s.y * z + s.z;
        let w = 2.2 * exp(sin(phase) - 1.0);
        // Each fades out where the rows are too far apart for it, some four
        // of its lengths off.
        let there = s.w * exp(-z * z * dot(s.xy, s.xy) / 570.0);
        height += there * (w - 1.025);
        lean += s.xy * (there * w * cos(phase));
        highest += s.w;
    }
    if (TURNING) {
        let up = stands(x, z);
        height *= up;
        lean *= up;
    }
    var at = vec3<f32>(x, height - u.swell[5].x, z);
    if (row > f32(SWELL_ROWS) - 0.5) {
        // Up to the horizon, a little under the sky's edge.
        at.y = z * 0.003;
    }
    var out: Swell;
    out.at = at;
    out.lean = vec3<f32>(lean, clamp(0.5 + 0.83 * height / highest, 0.0, 1.0));
    let ahead = at.y * u.view.w + at.z * u.view.z;
    var p = vec2<f32>(at.x, at.y * u.view.z - at.z * u.view.w) / u.optics.x;
    // None under a wave, where its water lets nothing through.
    if (ahead > 0.0) {
        p.y = max(p.y, (u.green.x - SOLID_DOWN) * ahead);
    }
    let q = vec2<f32>(u.view.x * p.x - u.view.y * p.y, u.view.y * p.x + u.view.x * p.y);
    // As deep as its row is far.
    out.position = vec4<f32>(q * u.frame.z / u.frame.xy, row / f32(SWELL_ROWS + 1u) * ahead, ahead);
    return out;
}

@fragment
fn fs_swell(in: Swell) -> @location(0) vec4<f32> {
    let p = field_position(in.position.xy, u.frame);
    let reach = length(in.at.xz);
    let water = water_at(normalize(in.at), in.at.xz, reach, in.lean.xy, in.lean.z);
    // So torn a sea mirrors no cloud: only how bright the sky is that way.
    var reflected = mix(u.horizon.rgb, u.zenith.rgb, min(water.reflects.y * 1.4, 1.0)) * 0.9;
    if (TURNING && u.glow.w < 0.5) {
        // The sea it grows from does.
        reflected = mix(sky(water.reflects, false, p), reflected, smoothstep(0.0, 0.5, u.glow.w));
    }
    var col = sea_over(water, reflected);
    // The sides turned from the light, those towards the ship and to the
    // left, darker than the backs, but for the haze before them.
    let side = clamp(1.0 - 0.85 * in.lean.y - 0.65 * in.lean.x, 0.35, 2.0);
    // What light the clouds shed on rough water, whatever it reflects.
    let shed = u.horizon.rgb * vec3<f32>(0.13, 0.19, 0.19) * side * (0.45 + 1.1 * water.reflects.y);
    if (TURNING) {
        let near = u.glow.w * (1.0 - water.haze);
        col = col * (1.0 + (side - 1.0) * near) + shed * (near * (1.0 - water.foam));
    } else {
        col = mix(col * side + shed * (1.0 - water.foam), col, water.haze);
    }
    // The wet glass dulls what is behind it.
    col = mix(col, u.horizon.rgb, 0.12 * u.rain.x);
    return encode(col);
}

// The corners past the glass, before those seas and nearer than they: for none of
// them to be drawn there, without looking in each pixel.
@vertex
fn vs_corners(@builtin(vertex_index) index: u32, @builtin(instance_index) i: u32) -> @builtin(position) vec4<f32> {
    return round_glass(ring(index, i, 1.005, 1.5));
}

@fragment
fn fs_corners() -> @location(0) vec4<f32> {
    // (`lens::outside`.)
    return encode(vec3<f32>(0.0021, 0.0021, 0.0030));
}

// A bolt of lightning over the sky (`porthole::PIECES` quads each): a
// channel from the cloud to the sea, branches off it and twigs off those,
// each a strip of short pieces, and a glow along all but the twigs.
struct Channel {
    @builtin(position) position: vec4<f32>,
    // Across it, pixels, in the glow -1 to 1.
    @location(0) across: f32,
    // Half its width, pixels, 0 for the glow; how bright it is there.
    @location(1) @interpolate(flat) half_width: f32,
    @location(2) bright: f32,
};

const LIMBS: u32 = 7u;
const TRUNK_PIECES: u32 = 32u;
const LIMB_PIECES: u32 = 12u;
const TWIG_PIECES: u32 = 6u;

// The point `t` of the way (0 to 1) along a jagged channel along `line` (its
// start and end): bends pushed aside, smaller ones on those, and smaller
// still, down to its `pieces`.
fn along_channel(line: vec4<f32>, seed: f32, pieces: f32, t: f32) -> vec2<f32> {
    let along = line.zw - line.xy;
    var off = 0.0;
    var size = 0.17;
    var each = pieces / 8.0;
    for (var k = 0; k < 3; k++) {
        let x = t * each;
        let i = floor(x);
        let row = seed + f32(k) * 13.0;
        off += (mix(hash21(vec2<f32>(i, row)), hash21(vec2<f32>(i + 1.0, row)), x - i) - 0.5) * size;
        size *= 0.45;
        each *= 2.83;
    }
    return line.xy + along * t + vec2<f32>(-along.y, along.x) * off * min(t * 5.0, 1.0);
}

// The channel that leaves one along `line` at `from`, turned off it by the
// `h` that is its own, `size` of its length.
fn branching(line: vec4<f32>, start: vec2<f32>, h: vec2<f32>, size: f32, floor_: f32) -> vec4<f32> {
    let along = line.zw - line.xy;
    let turn = select(-1.0, 1.0, h.x > 0.5) * (0.45 + 0.65 * h.y);
    let c = cos(turn);
    let s = sin(turn);
    let end = start + vec2<f32>(c * along.x - s * along.y, s * along.x + c * along.y) * size;
    return vec4<f32>(start, end.x, max(end.y, floor_));
}

@vertex
fn vs_bolt(@builtin(vertex_index) index: u32, @builtin(instance_index) instance: u32) -> Channel {
    const CORES: u32 = TRUNK_PIECES + LIMBS * (LIMB_PIECES + 2u * TWIG_PIECES);
    const EACH: u32 = CORES + TRUNK_PIECES / 4u + LIMBS * LIMB_PIECES / 4u;
    let which = instance / EACH;
    var piece = instance % EACH;
    let bolt = u.bolts[2u * which + 1u];
    var line = u.bolts[2u * which];
    var seed = bolt.x;
    // Which strip it is of, the glow's of four pieces to one.
    let glows = piece >= CORES;
    var step_ = 1u;
    if (glows) {
        piece = (piece - CORES) * 4u;
        step_ = 4u;
    }
    var pieces = TRUNK_PIECES;
    var width = 1.5;
    var bright = bolt.y;
    var tapers = 0.35;
    if (piece >= TRUNK_PIECES) {
        piece -= TRUNK_PIECES;
        let twig = piece >= LIMBS * LIMB_PIECES;
        if (twig) {
            piece -= LIMBS * LIMB_PIECES;
        }
        let each = select(LIMB_PIECES, 2u * TWIG_PIECES, twig);
        let limb = piece / each;
        piece = piece % each;
        // Off the trunk, further apart lower down, and shorter.
        let h = hash22(vec2<f32>(f32(limb) + 3.0, seed));
        let g = hash22(vec2<f32>(f32(limb) + 31.0, seed));
        let from_ = 0.06 + 0.80 * (f32(limb) + g.x) / f32(LIMBS);
        let start = along_channel(line, seed, f32(TRUNK_PIECES), from_);
        line = branching(line, start, h, (0.12 + 0.42 * (1.0 - from_)) * (0.5 + 0.8 * g.y), bolt.w);
        seed += 20.0 + f32(limb) * 3.0;
        pieces = LIMB_PIECES;
        width = 0.85;
        bright = bolt.z * (0.45 + 0.4 * g.y);
        tapers = 1.0;
        if (twig) {
            let second = piece / TWIG_PIECES;
            piece = piece % TWIG_PIECES;
            let k = hash22(vec2<f32>(f32(second) + 57.0, seed));
            let off = along_channel(line, seed, f32(LIMB_PIECES), 0.25 + 0.4 * f32(second) + 0.2 * k.y);
            line = branching(line, off, k, 0.30 + 0.25 * k.y, bolt.w);
            seed += 40.0 + f32(second);
            pieces = TWIG_PIECES;
            width = 0.55;
            bright *= 0.6;
        }
    }
    let side = quad_corner(index);
    let here = piece + u32(side.x) * step_;
    let whole = f32(pieces);
    let stride = f32(step_);
    let before = along_channel(line, seed, whole, max(f32(here) - stride, 0.0) / whole);
    let at = along_channel(line, seed, whole, f32(here) / whole);
    let after = along_channel(line, seed, whole, min(f32(here) + stride, whole) / whole);
    let way = after - before;
    let normal = vec2<f32>(-way.y, way.x) / max(length(way), 1e-5);
    let t = f32(here) / whole;
    var half_width = width + 1.0;
    if (glows) {
        half_width = select(17.0, 34.0, pieces == TRUNK_PIECES);
    }
    let p = at + normal * (side.y * 2.0 - 1.0) * half_width * u.frame.w;
    var out: Channel;
    out.across = (side.y * 2.0 - 1.0) * select(half_width, 1.0, glows);
    out.half_width = select(width, 0.0, glows);
    // The trunk comes out of the cloud; the branches run out in the air.
    let rises = select(1.0, smoothstep(0.0, 0.16, t), pieces == TRUNK_PIECES);
    out.bright = bright * rises * (1.0 - tapers * t * t);
    let rolled = vec2<f32>(u.view.x * p.x - u.view.y * p.y, u.view.y * p.x + u.view.x * p.y);
    out.position = select(vec4<f32>(0.0), round_glass(rolled), bright > 0.004);
    // Over the sky, but behind the great seas.
    out.position.z = 0.995 * out.position.w;
    return out;
}

@fragment
fn fs_bolt(in: Channel) -> @location(0) vec4<f32> {
    let shown = clamp(in.bright, 0.0, 1.0) * inside(in.position.xy);
    if (in.half_width == 0.0) {
        let near = 1.0 - in.across * in.across;
        return vec4<f32>(0.62, 0.68, 1.0, 0.30 * near * near * near * shown);
    }
    let cover = clamp(in.half_width + 0.5 - abs(in.across), 0.0, 1.0);
    return vec4<f32>(0.95, 0.96, 1.0, cover * shown);
}

// The sea and the sky as field point `bent` shows them, in linear light:
// either, or for a drop, which bends the view, whichever is there.
const SEA: i32 = 1;
const SKY: i32 = 2;
const EITHER: i32 = 0;

fn view_at(bent: vec2<f32>, d: vec3<f32>, which: i32) -> vec3<f32> {
    if (towering() && which == EITHER) {
        // A drop: the great seas as one slope up to where they end.
        let across = clamp(d.x / (0.78 * d.z), -1.0, 1.0);
        let line = mix(u.swell[5].z, select(u.swell[5].w, u.swell[5].y, across < 0.0), abs(across)) * d.z;
        if (d.y >= line) {
            return sky(d, true, bent);
        }
        let water = sea(normalize(vec3<f32>(d.x, d.y - line - 0.10, d.z)));
        return sea_over(water, sky(water.reflects, false, bent));
    }
    // The sky once a pixel: straight out, or as the sea reflects it.
    let on_sea = which == SEA || (which == EITHER && d.y < 0.0);
    if (!on_sea) {
        return sky(d, true, bent);
    }
    let water = sea(d);
    var col = sea_over(water, sky(water.reflects, false, bent));
    if (fog()) {
        col += beacon_on_sea(water.reflects, -d.y);
    }
    return col;
}

// The sights over `col`, the sea and the sky, as field point `bent` shows
// them: only the band they are in is read.
fn sighted(col: vec3<f32>, bent: vec2<f32>) -> vec3<f32> {
    let sight = sight_at(bent);
    return col * (1.0 - sight.a) + sight.rgb;
}

fn sight_at(bent: vec2<f32>) -> vec4<f32> {
    if (abs(bent.y - u.mist_edge.y) < u.mist_edge.z) {
        let pixel = vec2<f32>(u.frame.x + bent.x * u.frame.z, u.frame.y - bent.y * u.frame.z);
        return textureSampleLevel(sights, baked_sampler, (pixel - vec2<f32>(0.0, u.layer.x)) / vec2<f32>(2.0 * u.frame.x, u.layer.y), 0.0);
    }
    return vec4<f32>(0.0);
}

// A drop on the glass: a quad round it, drawn over the frame.
struct DropVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) drop: vec4<f32>,
};

@vertex
fn vs_drop(@builtin(vertex_index) index: u32, @builtin(instance_index) i: u32) -> DropVarying {
    let drop = u.drops[i];
    let side = quad_corner(index);
    // Along its trail and across it, no more than they cover.
    let trail = vec2<f32>(-u.sets.w, 1.0);
    let long = length(trail);
    let up = trail / long;
    let wide = drop.z + u.frame.w;
    let put = up * mix(-wide, drop.w * long + wide, side.y) + vec2<f32>(up.y, -up.x) * mix(-wide, wide, side.x);
    let at = (drop.xy + put) * u.frame.z / u.frame.xy;
    return DropVarying(vec4<f32>(at, 0.0, 1.0), drop);
}

// The frame again where the drop is, bent, shaded and shining.
@fragment
fn fs_drop(in: DropVarying) -> @location(0) vec4<f32> {
    let drop = drop_at(field_position(in.position.xy, u.frame), in.drop);
    if (drop.shade == 0.0 || inside(in.position.xy) == 0.0) {
        discard;
    }
    let p = field_position(in.position.xy, u.frame);
    var col = glass(p, drop);
    if (towering()) {
        // The hills behind it are not known here (`view_at`): the trail it
        // leaves lets them through.
        col.a = mix(1.0, 0.22, smoothstep(0.9, 1.3, length(p - in.drop.xy) / in.drop.z));
    }
    return col;
}

struct MistVarying {
    @builtin(position) position: vec4<f32>,
    // Its colour, encoded.
    @location(0) @interpolate(flat) colour: vec3<f32>,
    // The way out through the glass (`way`).
    @location(1) @interpolate(linear) out_: vec3<f32>,
};

// The weather closing in at a change of stop, and drawing off again: a bank
// of it standing on the horizon, growing up the sky and coming in over the
// sea till it is all there is; in soft billows blown along, lit through by
// the sun or the moon behind it. A fan of quads (`porthole::RING`).
@vertex
fn vs_mist(@builtin(vertex_index) index: u32, @builtin(instance_index) i: u32) -> MistVarying {
    let p = ring(index, i, 0.0, 1.0);
    return MistVarying(round_glass(p), encode(u.mist.rgb).rgb, way(p));
}

@fragment
fn fs_mist(in: MistVarying) -> @location(0) vec4<f32> {
    let p = field_position(in.position.xy, u.frame);
    let t = u.scene_look.w;
    // Two depths of it, the nearer blown by faster,
    // drawn out along the horizon.
    let q = level(p) * vec2<f32>(0.55, 1.35);
    let far = billows(q * 0.31 + vec2<f32>(t * 0.014, t * 0.002));
    let near = billows(q * 0.62 + vec2<f32>(t * 0.036, t * 0.005) + far.x * 0.12);
    let body = far.x * 0.6 + near.x * 0.4;
    let much = u.mist.w;
    let away = 1.0 / dot(in.out_, in.out_);
    let up = in.out_.y * sqrt(away);
    // How far off the horizon it has come here, ragged; and how thick.
    let off = select(-1.9 * up, 1.7 * up, up > 0.0);
    let edge = much * 2.0 - 0.35 + (body - 0.5) * 0.38;
    let bank = smoothstep(edge + 0.24, edge - 0.24, off) * smoothstep(0.0, 0.15, much);
    let thick = 1.0 - exp(-(1.2 + 5.0 * much) * (0.35 + body));
    let cover = mix(bank * thick, 1.0, smoothstep(0.90, 0.99, much));
    let towards = max(dot(in.out_, u.light.xyz), 0.0);
    let two = towards * towards * away;
    let through = two * two;
    let glow = u.light.w * (0.18 * through + 0.4 * through * through * through * through);
    let lit = 0.92 + 0.55 * (body - 0.5) + glow;
    // Near enough the encoding of it.
    return vec4<f32>(in.colour * sqrt(lit), cover);
}

// A bubble in the cell of `at` that has one: its rim lit from above, and a
// glint on it.
fn bubble(at: vec2<f32>, few: f32) -> f32 {
    let h = hash22(floor(at));
    let o = (fract(at) - 0.25 - 0.5 * h.yx) / (0.05 + 0.16 * h.y * h.y);
    let r2 = dot(o, o);
    let rim = max(1.0 - abs(r2 - 0.72) * 3.6, 0.0);
    let g = o - vec2<f32>(-0.32, 0.42);
    let glint = max(1.0 - dot(g, g) * 9.0, 0.0);
    return step(few, h.x) * (rim * (0.30 + 0.35 * o.y) + glint * glint * 0.9);
}

// The sea over the glass: a storm's now and then, and at a change of stop
// the one that hides it (`porthole::Wave`). Under its line, which laps along
// the glass as the horizon lies, the light comes down from the surface in
// shafts and loses its red first, then its green; foam breaks up under the
// line, and where it struck the water is white and clears; bubbles rise.
// Over the line it leaves a film, running down in streaks, and beads. The two
// have pipelines of their own, which cover as much of the glass as each may.
@vertex
fn vs_wave_under(@builtin(vertex_index) index: u32, @builtin(instance_index) i: u32) -> Varying {
    var q = level(ring(index, i, 0.0, 1.0));
    q.y = min(q.y, u.green.x + LAPS_UP);
    return Varying(round_glass(unlevel(q)));
}

@vertex
fn vs_wave_spray(@builtin(vertex_index) index: u32, @builtin(instance_index) i: u32) -> OnGlass {
    return over_line(index, i, 0.42);
}

@vertex
fn vs_wave_film(@builtin(vertex_index) index: u32, @builtin(instance_index) i: u32) -> OnGlass {
    return over_line(index, i, FILM_UP);
}

struct OnGlass {
    @builtin(position) position: vec4<f32>,
    // Its colour, encoded.
    @location(0) @interpolate(flat) colour: vec3<f32>,
};

// From as low as its line laps to `up` over it.
fn over_line(index: u32, i: u32, up: f32) -> OnGlass {
    var q = level(ring(index, i, 0.0, 1.0));
    // (As far down as it may lap, rough as it is.)
    let down = 0.45 * mix(0.34, 0.46, u.wave.x) + 0.06;
    q.y = clamp(q.y, u.green.x - down, u.green.x + up);
    return OnGlass(round_glass(unlevel(q)), encode(light_in_water() * vec3<f32>(0.86, 0.95, 0.96)).rgb);
}

// How far over it there is a film left, less where the line laps.
const FILM_UP: f32 = 0.95;

// How far over its line the water laps, at most, and as much more as the edge
// of a ring's quad may cut off; and how far under it it lets nothing through.
const LAPS_UP: f32 = 0.32;
const SOLID_DOWN: f32 = 0.45;

// How deep `q` of the level glass is under the water's edge, which laps.
fn under_line(q: vec2<f32>) -> f32 {
    let t = u.green.z;
    let laps = wave_tile(vec2<f32>(q.x * 0.17 + t * 0.040, 0.37 + t * 0.019));
    return u.green.x + (laps.w - 0.45) * mix(0.34, 0.46, u.wave.x) - q.y;
}

// The lace of its foam, over `heaps`.
fn lacing(q: vec2<f32>, heaps: f32) -> vec4<f32> {
    return wave_tile(q * vec2<f32>(0.62, 0.80) + vec2<f32>(-u.green.z * 0.040, -u.green.y * 0.13) + heaps * 0.10);
}

// By night there is a little left of it.
fn light_in_water() -> vec3<f32> {
    return u.mist.rgb + vec3<f32>(0.006, 0.012, 0.014);
}

// What is over its line: spray thrown up ahead of it as it comes; and, as it
// goes, the glass still running. Each has the lip of the water as much as it
// has the wave.
@fragment
fn fs_wave_spray(in: OnGlass) -> @location(0) vec4<f32> {
    let q = level(field_position(in.position.xy, u.frame));
    let over = -under_line(q);
    if (over <= 0.0) {
        return vec4<f32>(0.0);
    }
    let lace = lacing(q, 0.5);
    let spray = smoothstep(0.50, 0.72, lace.z * 0.30 + lace.w * 0.75) * exp(-over * 7.0) * u.wave.x;
    let lip = exp(-over * over * 9000.0);
    return vec4<f32>(in.colour, min((spray * 0.8 + lip * 0.5) * goes(), 1.0));
}

// How much of the spray is left as the water runs off: soon none, and not
// drawn.
fn goes() -> f32 {
    return max(1.0 - 3.0 * u.wave.z, 0.0);
}

@fragment
fn fs_wave_film(in: OnGlass) -> @location(0) vec4<f32> {
    let q = level(field_position(in.position.xy, u.frame));
    let over = -under_line(q);
    if (over <= 0.0) {
        return vec4<f32>(0.0);
    }
    let run = wave_tile(vec2<f32>(q.x * 0.95 + 0.03 * sin(q.y * 9.0), 0.21 + q.y * 0.07 + u.green.z * 0.016)).w;
    // Dry by the time the wave is no longer drawn (`SHOWS`).
    let wet = exp(-over * 1.5) * smoothstep(FILM_UP - 0.4, 0.3, over) * smoothstep(-1.4, -0.8, u.green.x);
    let lip = exp(-over * over * 9000.0);
    return vec4<f32>(in.colour, (smoothstep(0.42, 0.74, run) * wet * 0.45) * u.wave.z + lip * 0.5 * (1.0 - goes()));
}

@fragment
fn fs_wave_under(in: Varying) -> @location(0) vec4<f32> {
    let q = level(field_position(in.position.xy, u.frame));
    let depth = under_line(q);
    if (depth < 0.0) {
        return vec4<f32>(0.0);
    }
    let t = u.green.z;
    let rough = u.wave.x;
    // Its foam and its murk: heaps of it, turning over as they rise.
    let heaps = billows(q * 0.42 + vec2<f32>(t * 0.031, -u.green.y * 0.10)).x;
    let lace = lacing(q, heaps);
    // What light is left of it, by colour; and how near the line it is.
    let fades = exp(-depth * vec4<f32>(3.4, 1.35, 1.05, 6.5));
    let shaft = wave_tile(vec2<f32>(q.x * 0.30 + q.y * 0.13 + t * 0.011, t * 0.019)).w;
    let shine = smoothstep(0.38, 0.80, shaft) * fades.z;
    var water = vec3<f32>(0.006, 0.050, 0.068) + vec3<f32>(0.13, 0.30, 0.29) * fades.rgb + vec3<f32>(0.05, 0.17, 0.16) * shine;
    water *= 0.72 + 0.56 * heaps;
    // White where it is full of air: under the line, and all of it where it
    // has just struck.
    let airy = min(u.wave.w + 0.72 * fades.w + 0.10, 1.05);
    let foam = smoothstep(0.98 - airy, 1.32 - airy, heaps * 0.50 + lace.w * 0.55);
    let white = mix(vec3<f32>(0.34, 0.62, 0.62), vec3<f32>(0.86, 0.96, 0.96), min(fades.w + 0.55 * u.wave.w, 1.0));
    water = mix(water, white * (0.70 + 0.30 * lace.z + 0.25 * heaps), foam * 0.92);
    // Bubbles, large and few, small and many, swaying up.
    let sway = q.x + 0.018 * sin(q.y * 11.0 + t * 2.3);
    let few = 0.80 - 0.25 * u.wave.w - 0.12 * rough;
    let size = select(17.0, 8.0, heaps > 0.47);
    let shown = bubble(vec2<f32>(sway, q.y - t * 0.20) * size, few - 0.10);
    water += vec3<f32>(0.42, 0.62, 0.60) * (shown * (0.35 + 0.65 * fades.z));
    // The line itself, where the water climbs the glass a little.
    water += vec3<f32>(0.55, 0.62, 0.60) * exp(-depth * depth * 9000.0) * 0.6;
    let thick = min(0.62 + depth * 1.7, 1.0);
    return vec4<f32>(encode(light_in_water() * water).rgb, max(thick, foam * 0.95));
}

// The billows at `at` (tile units), baked (`fs_bake_mist`).
fn billows(at: vec2<f32>) -> vec4<f32> {
    let uv = (fract(at) * (TILE - 2.0) + 1.0 + MIST_AT) / BAKE_SIZE;
    return textureSampleLevel(baked, baked_sampler, uv, 0.0);
}

// The frame at a pixel that looks out along `d`: `which` is there.
fn seen(at: View, d: vec3<f32>, which: i32) -> vec4<f32> {
    return encode(dulled(sighted(view_at(at.bent, d, which), at.bent)));
}

// The wet glass dulls what is behind it.
fn dulled(col: vec3<f32>) -> vec3<f32> {
    if (rain_shown()) {
        return mix(col, u.horizon.rgb, 0.12 * u.rain.x);
    }
    return col;
}

// The frame at point `p` of the glass, seen through `drop`.
fn glass(p: vec2<f32>, drop: Drop) -> vec4<f32> {
    let bent = p * (1.0 + 0.05 * smoothstep(BEVEL, 1.0, length(p))) + drop.bend;
    let col = dulled(sighted(view_at(bent, ray(bent), EITHER), bent));
    return encode(col * drop.shade + u.cloud_lit.rgb * 0.6 * drop.shine);
}
