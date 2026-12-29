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
    moon_phase: vec4<f32>,
    // The sky at the zenith and how much the stars show; at the horizon and
    // the haze's density a metre.
    zenith: vec4<f32>,
    horizon: vec4<f32>,
    // The glow round the sun, and the sea's own colour under the surface.
    glow: vec4<f32>,
    water: vec4<f32>,
    // The clouds: shaded and lit colours; the direction the light on them
    // comes from (the sun, or the moon at night).
    cloud_shade: vec4<f32>,
    cloud_lit: vec4<f32>,
    light: vec4<f32>,
    // The cloud strip (`fs_bake_clouds`): how far the clouds have drifted
    // since it was baked (radians of azimuth), one over its span, and one
    // over the sine of the highest elevation it holds.
    strip: vec4<f32>,
    // For the bake: its middle, in the drifting clouds' azimuth; the cover (0..1), the clouds'
    // scale and kind (0 cumulus, 1 stratus, 2 torn); the stop's seed.
    bake: vec4<f32>,
    bake_seed: vec4<f32>,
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
    // Green water over the glass: its line's height (field units), how
    // long it has been over (seconds), seconds (wrapping), and the bolt's
    // segments; the lightning:
    // the bolt's brightness, the flash's, and the bolt's bearing span.
    green: vec4<f32>,
    flash: vec4<f32>,
    // The bolt: points along it, bearing and sine of elevation, two each,
    // from the cloud base down to the sea.
    bolt: array<vec4<f32>, 8>,
    // A lighthouse on the horizon (in fog): its bearing, which way its
    // beam points (0 at the ship), and how bright it shows.
    beacon: vec4<f32>,
    // The first column of the heavens drawn this frame; the aurora's strength, how much ships' lamps show, seconds.
    scene_look: vec4<f32>,
    // The mist over the glass at a change of stop: its colour and how
    // thick; the radius it has cleared back to from the rim, then the band
    // of the glass the sight layer's shapes are in: its middle and half its
    // height (less than nothing when there are none).
    mist: vec4<f32>,
    mist_edge: vec4<f32>,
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
// The strip's share of the baked texture's height.
const STRIP_ROWS: f32 = 512.0;
const BAKE_SIZE: vec2<f32> = vec2<f32>(1024.0, 1280.0);
// The wave tile's side in texels, its first row and column a copy of its
// last's neighbours, so it repeats without a seam.
const TILE: f32 = 256.0;
// The mist's billows, a tile as the waves' is: its corner.
const MIST_AT: vec2<f32> = vec2<f32>(512.0, 512.0);
// The moon's face, baked beside the wave tile: its corner and side in texels.
const MOON_AT: vec2<f32> = vec2<f32>(256.0, 512.0);
const MOON_SIDE: f32 = 128.0;

fn rain_shown() -> bool {
    // The squall, the gale, the thunderstorm and the hurricane.
    return CONDITION == 2 || CONDITION == 3 || CONDITION == 12 || CONDITION == 13;
}

fn fog() -> bool {
    return CONDITION == 4;
}

// Weathers whose cloud covers the whole sky.
fn overcast() -> bool {
    return rain_shown() || CONDITION == 10;
}

// Weathers whose cloud is so thick that neither the sun nor the moon has a
// glow in it or an edge on it; under a thunderstorm's or a hurricane's
// (`pathless`) there is no path of light on the sea either.
fn sunless() -> bool {
    return lightning_shown();
}

fn pathless() -> bool {
    return CONDITION == 12 || CONDITION == 13;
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

// A gale, a hurricane or a thunderstorm.
fn lightning_shown() -> bool {
    return gale() || CONDITION == 12;
}

fn milky_way() -> bool {
    return CONDITION == 9;
}

// Seas that glow where they break: a clear night's, moonlit or not.
fn glowing() -> bool {
    return moonlit() || milky_way();
}

fn snow() -> bool {
    return CONDITION == 10;
}

fn stars_shown() -> bool {
    return STARS;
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

// A disc of angular radius `r` round `centre`, `d` away: 1 inside, 0
// outside, soft over a pixel.
fn disc(d: vec3<f32>, centre: vec3<f32>, r: f32) -> f32 {
    let off = length(d - centre);
    let pixel = u.frame.w * u.optics.x;
    return 1.0 - smoothstep(r - pixel, r + pixel, off);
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
fn moon(p: vec2<f32>) -> vec4<f32> {
    let o = (p - u.moon.xy) * u.moon.z;
    let off = dot(o, o);
    if (off >= 1.2) {
        return vec4<f32>(0.0);
    }
    let edge = u.frame.w * u.moon.z;
    let inside = 1.0 - smoothstep(1.0 - edge, 1.0 + edge, sqrt(off));
    let z = sqrt(max(1.0 - off, 0.0));
    // Its face lit where it turns to the sun, darker towards the limb.
    let lit = smoothstep(-0.05, 0.1, o.x * u.moon_phase.x + o.y * u.moon_phase.y - z * u.moon_phase.z);
    let face = textureSampleLevel(baked, baked_sampler, (MOON_AT + (o * 0.5 + 0.5) * MOON_SIDE) / BAKE_SIZE, 0.0).r;
    return vec4<f32>(u.moon_light.rgb * inside * (lit + u.moon_light.w) * face, inside);
}

// Stars, fixed to the sky, in cells over it.
fn stars(d: vec3<f32>) -> vec3<f32> {
    let q = d.xz / (1.0 + d.y) * 90.0;
    let cell = floor(q);
    let h = hash22(cell);
    let at = cell + 0.15 + 0.7 * h;
    let off = (q - at) * 3.0;
    // Most cells empty; a few bright stars among many faint.
    let bright = max(h.x - 0.72, 0.0) * 3.6;
    // From faint to a rare brilliant one, blue-white to amber.
    let much = h.y * h.y * h.y;
    let tint = mix(vec3<f32>(1.0, 0.78, 0.55), vec3<f32>(0.72, 0.86, 1.0), fract(h.y * 37.0));
    return tint * (bright * bright * (0.25 * h.y + 1.6 * much * h.y) * exp(-dot(off, off) * (6.0 - 3.0 * much)) * smoothstep(0.0, 0.1, d.y));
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
    let uv = (GALAXY_AT + (at - GALAXY_FROM) / (GALAXY_TO - GALAXY_FROM) * GALAXY_SIZE) / BAKE_SIZE;
    let g = textureSampleLevel(baked, baked_sampler, uv, 0.0);
    let core = 1.0 + 1.5 * exp(-d.y * 5.0);
    let tint = mix(vec3<f32>(0.7, 0.78, 1.0), vec3<f32>(1.0, 0.9, 0.75), g.b * exp(-d.y * 3.0));
    return tint * (g.r * core * 0.085 + g.g) * smoothstep(0.0, 0.12, d.y);
}

// Snow driving past outside: three depths of flakes, the nearer larger,
// softer and faster, slanting with the wind, falling whichever way the ship
// rolls. A flake to a cell of each depth's grid, but for some; each is a quad
// drawn over the frame (`porthole::FLAKES` of them).
struct Flake {
    @builtin(position) position: vec4<f32>,
    // From its middle, in cells.
    @location(0) off: vec2<f32>,
    // Its size and how soft it is, how much it covers, how drawn out.
    @location(1) @interpolate(flat) look: vec4<f32>,
};

@vertex
fn vs_flake(@builtin(vertex_index) index: u32, @builtin(instance_index) instance: u32) -> Flake {
    let t = u.scene_look.w;
    // The cells a side of each depth: the glass's width and one over.
    var i = instance;
    var depth = 0.0;
    var across = 21u;
    if (i >= 441u) {
        i -= 441u;
        depth = 1.0;
        across = 38u;
        if (i >= 1444u) {
            i -= 1444u;
            depth = 2.0;
            across = 55u;
        }
    }
    let scale = 9.0 + depth * 8.0;
    let fall = vec2<f32>(0.35 + 0.1 * depth, -0.9 + 0.25 * depth) * t * (1.0 - 0.22 * depth) + depth * 17.3;
    let cell = floor(fall - 1.05 * scale) + vec2<f32>(f32(i % across), f32(i / across));
    let h = hash22(cell);
    let wobble = vec2<f32>(sin(t * 1.3 + h.x * 20.0), cos(t * 1.1 + h.y * 20.0)) * 0.12;
    let at = cell + 0.2 + 0.6 * h + wobble;
    let size = (0.035 + 0.045 * fract(h.y * 7.3)) * (1.0 - 0.2 * depth);
    let soft = size * (0.9 - 0.25 * depth);
    // Drawn out a little along the way it falls, the nearest most.
    let reach = (size + soft) * vec2<f32>(1.7, 1.45);
    let side = quad_corner(index);
    var out: Flake;
    out.off = (side * 2.0 - 1.0) * reach;
    out.look = vec4<f32>(size - soft, size + soft, 0.6 - 0.15 * depth, 0.7 + 0.1 * depth);
    // Off the level, onto the glass.
    let q = (at + out.off - fall) / scale;
    let p = vec2<f32>(u.view.x * q.x - u.view.y * q.y, u.view.x * q.y + u.view.y * q.x);
    // Nothing of a cell without one, nor of one all past the rim, where it
    // would only be painted over.
    let shown = h.x >= 0.3 && length((at - fall) / scale) < 1.06 + length(reach) / scale;
    out.position = select(vec4<f32>(0.0), vec4<f32>(p * u.frame.z / u.frame.xy, 0.0, 1.0), shown);
    return out;
}

// A flake, lit as the cloud is.
@fragment
fn fs_flake(in: Flake) -> @location(0) vec4<f32> {
    let r = length(vec2<f32>(in.off.x * 0.9 + in.off.y * 0.35, in.off.y * in.look.w));
    let cover = (1.0 - smoothstep(in.look.x, in.look.y, r)) * in.look.z;
    return vec4<f32>(encode(u.cloud_lit.rgb * 1.15).rgb, cover * inside(in.position.xy));
}

// The sky without what is sharp or quick in it, drawn ahead (`fs_heavens`):
// its light, and how much of a light behind its clouds and haze comes
// through (in a thunderstorm, how much of the lightning lights up). Its
// texels are the cloud strip's.
@group(0) @binding(5) var heavens: texture_2d<f32>;

// The whole sky at `d`: the heavens, and in them the sun or the moon and the
// stars (`lights`; the sea glitters with them instead; the moon at `p` on
// the glass), the lightning and the lighthouse in the fog.
fn sky(d: vec3<f32>, lights: bool, p: vec2<f32>) -> vec3<f32> {
    let az = bearing(d);
    let uv = vec2<f32>((az - u.strip.x) * u.strip.y + 0.5, 1.0 - d.y * u.strip.z);
    let far = textureSampleLevel(heavens, baked_sampler, uv, 0.0);
    var col = far.rgb;
    if (lights && (SUN || MOON || stars_shown())) {
        var light = vec3<f32>(0.0);
        if (SUN) {
            light += u.sun_light.rgb * disc(d, u.sun.xyz, u.sun.w);
        }
        // The moon hides the stars behind it, dark side and all.
        var hidden = 0.0;
        if (MOON) {
            let face = moon(p);
            light += face.rgb;
            hidden = face.a;
        }
        if (stars_shown()) {
            light += stars(d) * u.zenith.w * (1.0 - hidden);
            if (milky_way()) {
                light += galaxy(d) * u.zenith.w;
            }
        }
        col += light * far.a;
    }
    if (lightning_shown() && (EVENTS & 1u) != 0u) {
        col += lightning(az, d.y, lights) * far.a;
    }
    if (fog()) {
        col += beacon(az, d.y);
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
    if (high_latitude() && u.scene_look.y > 0.0) {
        col += aurora(az, e);
    }
    let c = textureLoad(baked, vec2<i32>(px), 0);
    if (overcast() || c.x > 0.002) {
        // Lit where the cloud thins towards the light.
        let to_light = vec2<f32>(u.light.x - d.x, d.y - u.light.y);
        let g = c.zw;
        let facing = clamp(0.5 - 0.5 * dot(g, to_light) * inverseSqrt(dot(g, g) * dot(to_light, to_light) + 1e-4), 0.0, 1.0);
        let lit = facing * (1.0 - 0.6 * c.y);
        var cloud = mix(u.cloud_shade.rgb, u.cloud_lit.rgb, lit);
        // A silver edge round the sun or the moon, where the cloud is thin.
        if (!sunless()) {
            let mu = max(dot(d, u.light.xyz), 0.0);
            cloud += u.cloud_lit.rgb * pow(mu, 24.0) * (1.0 - c.y) * u.light.w;
        }
        // Low clouds sink into the haze.
        cloud = mix(u.horizon.rgb, cloud, smoothstep(0.0, 0.12, e));
        col = mix(col, cloud, c.x);
    }
    // The haze thickens towards the horizon, to fog over everything.
    var haze = u.horizon.rgb;
    if (fog()) {
        // Fog drifting past in banks, thicker and thinner.
        haze *= 0.86 + 0.28 * noise(vec2<f32>(az * 5.0 - u.rain.y * 0.08, e * 14.0));
    }
    let clear = 1.0 - exp(-e * u.optics.z);
    let through = select(1.0 - c.x, 0.2 + 0.8 * c.x, lightning_shown());
    return vec4<f32>(mix(haze, col, clear), through * clear);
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

// The lighthouse's beam in the fog: a shaft lit along it as it sweeps, its
// lamp glaring as it turns to the ship.
fn beacon(az: f32, e: f32) -> vec3<f32> {
    let off = az - u.beacon.x;
    let side = sin(u.beacon.y);
    let facing = max(cos(u.beacon.y), 0.0);
    let height = e - 0.004;
    // The shaft reaches out to the side it points, as far as it is turned.
    let along = select(0.0, exp(-abs(off) / (0.6 * abs(side) + 0.02)), off * side > 0.0);
    let shaft = along * exp(-height * height / (0.0006 + 0.004 * abs(off)));
    let lamp = exp(-(off * off + height * height) / 0.0004);
    let glare = facing * facing * facing * facing;
    let halo = exp(-sqrt(off * off + height * height) * 6.0);
    let light = shaft * 0.25 + lamp * (0.3 + 3.0 * glare) + glare * 0.25 * halo;
    return vec3<f32>(1.0, 0.92, 0.75) * light * u.beacon.z;
}

// The lightning at bearing `az` and elevation (its sine) `e`: the bolt,
// and the flash lighting the cloud round it, but for how much of it there is.
// Its jags are lost in the sea's waves: there (`traced` false) it is a line
// from its top to its foot.
fn lightning(az: f32, e: f32, traced: bool) -> vec3<f32> {
    let towards = exp(-abs(az - 0.5 * (u.flash.z + u.flash.w)) * 3.0);
    var light = u.flash.y * towards;
    if (!traced && az > u.flash.z - 0.06 && az < u.flash.w + 0.06) {
        // The last point holds its foot, however few it has.
        let foot = u.bolt[7].zw;
        let top = u.bolt[0].xy;
        let k = clamp((top.y - e) / max(top.y - foot.y, 1e-4), 0.0, 1.0);
        let near = abs(az - mix(top.x, foot.x, k));
        light += u.flash.x * (exp(-near / 0.0022) * 3.0 + exp(-near / 0.012) * 0.4);
    }
    if (traced && az > u.flash.z - 0.03 && az < u.flash.w + 0.03) {
        var near = 1e3;
        let at = vec2<f32>(az, e);
        // Its points are evenly spaced down to the sea: only the segments
        // about this height, and as many as the uniforms say, so the loop
        // stays a loop.
        let first = u.bolt[0].y;
        let last = u32(u.green.w);
        let k = clamp((first - e) / max(first - u.bolt[7].w, 1e-4), 0.0, 1.0) * u.green.w;
        let from_k = u32(max(k - 1.0, 0.0));
        for (var i = from_k; i < min(from_k + 3u, last); i++) {
            let pair = u.bolt[i / 2u];
            let next = u.bolt[(i + 1u) / 2u];
            let a = select(pair.xy, pair.zw, (i & 1u) == 1u);
            let b = select(next.xy, next.zw, (i & 1u) == 0u);
            let ab = b - a;
            let h = clamp(dot(at - a, ab) / max(dot(ab, ab), 1e-8), 0.0, 1.0);
            near = min(near, length(at - a - ab * h));
        }
        let pixel = u.frame.w * u.optics.x;
        light += u.flash.x * (smoothstep(1.6 * pixel, 0.4 * pixel, near) * 4.0 + exp(-near / 0.006) * 0.5);
    }
    return vec3<f32>(0.75, 0.8, 1.0) * light;
}

// The wave tile at `at` (tile units): its slope, foam's grain, height.
fn wave_tile(at: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(waves, repeating, at, 0.0);
}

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
};

// The sea at `d` (looking down): its waves, glitter where they catch the
// sun or the moon, whitecaps and the wash along the hull, the water under
// them, and the haze between.
fn sea(d: vec3<f32>) -> Sea {
    let down = -d.y;
    let reach = u.optics.y / max(down, 1e-4);
    let at = d.xz * reach;
    // Two layers of the tile, the swell and the chop across it; each fades
    // flat where a pixel's footprint on the sea (which grows with the
    // square of the distance, looking along it) outgrows its waves, before
    // they would shimmer.
    let big = wave_tile(at * u.waves.z + u.wave_shift.xy);
    let small = wave_tile(rotate(at, 0.9) * u.waves.w + u.wave_shift.zw);
    let footprint = -reach * reach * u.optics.w;
    let far_big = exp(footprint * u.waves.z);
    let far_small = exp(footprint * u.waves.w);
    let slope = big.xy * (u.waves.x * far_big) + rotate(small.xy, -0.9) * (u.waves.y * far_small);
    let n = normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
    var out: Sea;
    out.reflects = reflect(d, n);
    out.reflects.y = abs(out.reflects.y);
    let cos_v = clamp(dot(-d, n), 0.0, 1.0);
    let f = 1.0 - cos_v;
    let f2 = f * f;
    out.fresnel = 0.02 + 0.98 * f2 * f2 * f;
    // The water lighter on faces turned to the eye, and where the light
    // comes through a crest.
    out.body = u.water.rgb * (0.5 + 0.6 * cos_v + 0.9 * big.w * far_big);
    // Glitter: the light's highlight, rougher further off, where the sea's
    // many small slopes blur it into a path.
    out.over = vec3<f32>(0.0);
    if (!pathless()) {
        let h = normalize(u.light.xyz - d);
        let smooth_by = u.glint.w / (1.0 + reach * 0.01);
        out.over = u.glint.rgb * pow(max(dot(n, h), 0.0), smooth_by) * sqrt(smooth_by) * 0.08;
    }
    // Whitecaps where the swell and the chop pile up past breaking.
    let crest = big.w * far_big + small.w * far_small * 0.6;
    var foam = smoothstep(0.0, 0.12, crest - u.foam.w) * (0.4 + 0.6 * small.z);
    if (gale()) {
        // Foam blown into long streaks down the wind, over the backs of
        // the waves; lost in the mist as it comes over them.
        let clear = 1.0 - smoothstep(0.2, 0.5, u.mist.w) * step(2.0, u.mist_edge.x);
        if (clear > 0.0) {
            let streak = wave_tile(at * vec2<f32>(0.08, 0.6) * u.waves.w + u.wave_shift.zw * 0.3);
            foam = max(foam, smoothstep(0.62, 0.8, streak.w) * smoothstep(0.3, 0.7, big.w) * 0.7 * clear);
        }
    }
    out.foam = foam * far_big;
    // The wash along the hull: water churned white in streaks streaming
    // past, and on a clear night glowing where it is broken.
    let hull = smoothstep(16.0, 5.0, reach);
    var lit = 0.0;
    // Without the branch the glowing sea fits four threads.
    if (glowing() || hull > 0.0) {
        let churn = wave_tile(at * vec2<f32>(0.05, 0.4) + u.wave_shift.xy * vec2<f32>(6.0, 0.0));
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
        out.over = vec3<f32>(0.02, 0.44, 0.62) * lit;
    }
    out.haze = 1.0 - exp(-reach * u.horizon.w);
    return out;
}

// The sea finished over `reflected`, the sky it reflects.
fn sea_over(s: Sea, reflected: vec3<f32>) -> vec3<f32> {
    var col = mix(s.body, reflected, s.fresnel) + s.over;
    col = mix(col, u.foam.rgb, s.foam);
    return mix(col, u.horizon.rgb, s.haze);
}

// The window's edge, laid over all that is seen through it: the view cut off
// softly at the glass, a thin bright bevel on it, and darkening into the
// thick glass towards it. A ring of quads (`porthole::RING`), so no pixel
// further in pays for it.
@vertex
fn vs_rim(@builtin(vertex_index) index: u32, @builtin(instance_index) i: u32) -> Varying {
    return Varying(round_glass(ring(index, i, 0.86, 1.05)));
}

@fragment
fn fs_rim(in: Varying) -> @location(0) vec4<f32> {
    let r = length(field_position(in.position.xy, u.frame));
    let pixel = u.frame.w;
    let shown = 1.0 - smoothstep(1.0 - 2.5 * pixel, 1.0, r);
    let thick = smoothstep(0.86, 1.0, r);
    let b = (r - 0.985) / 0.006;
    let l = (r - 1.02) / 0.008;
    // What the thick glass takes, as it is once encoded; the bevel over it.
    let dark = 1.0 - pow(1.0 - 0.4 * thick, 0.42);
    let bevel = 0.2 * exp(-b * b);
    let cover = mix(1.0, dark + bevel - dark * bevel, shown);
    let lip = encode(OUTSIDE + vec3<f32>(exp(-l * l) * 0.004)).rgb;
    return vec4<f32>(mix(lip, vec3<f32>(0.85 * bevel), shown) / max(cover, 1e-4), cover);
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

// The sea and the sky are drawn apart, each by a shader with nothing of the
// other in it: the glass's ring, what is past the horizon held back to it;
// open in the middle where the mist is solid. The sea first, a little over
// the line, and the sky over it, so no pixel is missed between them.
fn part(index: u32, i: u32, sea: bool) -> vec4<f32> {
    var q = level(ring(index, i, max(u.mist_edge.w - 0.02, 0.0), 1.003));
    let horizon = -u.view.w / (u.view.z * u.optics.x);
    let line = horizon + select(0.0, 2.0 * u.frame.w, sea);
    if ((q.y > line) == sea) {
        // To where its circle meets the horizon, so the two parts leave no
        // gap between them at the rim.
        let reach = sqrt(max(dot(q, q) - line * line, 0.0));
        q = vec2<f32>(select(-reach, reach, q.x > 0.0), line);
    }
    return round_glass(unlevel(q));
}

@vertex
fn vs_sea(@builtin(vertex_index) index: u32, @builtin(instance_index) i: u32) -> Varying {
    return Varying(part(index, i, true));
}

@vertex
fn vs_sky(@builtin(vertex_index) index: u32, @builtin(instance_index) i: u32) -> Varying {
    return Varying(part(index, i, false));
}

@fragment
fn fs_sea(in: Varying) -> @location(0) vec4<f32> {
    return seen(field_position(in.position.xy, u.frame), SEA);
}

@fragment
fn fs_sky(in: Varying) -> @location(0) vec4<f32> {
    return seen(field_position(in.position.xy, u.frame), SKY);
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

// The cloud strip, once a stop and when the clouds drift off it.
@fragment
fn fs_bake_clouds(in: Varying) -> @location(0) vec4<f32> {
    let px = in.position.xy;
    let az = u.bake.x + (px.x / BAKE_SIZE.x - 0.5) / u.strip.y;
    let e = max(1.0 - px.y / STRIP_ROWS, 0.0) / u.strip.z;
    let step = 1.0 / (BAKE_SIZE.x * u.strip.y);
    let here = density(az, e);
    let ax = density(az + step, e) - here;
    let ey = density(az, e - 1.0 / (STRIP_ROWS * u.strip.z)) - here;
    let cover = u.bake.y;
    let edge = 1.0 - cover;
    let soft = select(0.12, 0.2, u.bake.w == 1.0);
    // An overcast closes over: a whole layer, lighter and darker.
    let closed = smoothstep(0.75, 0.95, cover);
    let c = mix(smoothstep(edge - 0.02, edge + soft, here), 1.0, closed);
    let thick = clamp(mix((here - edge) * 2.5, here * 1.6 - 0.3, closed), 0.0, 1.0);
    let g = vec2<f32>(ax, ey) * 60.0 * (1.0 - 0.7 * closed);
    return vec4<f32>(c, thick, g);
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

// The clouds' density in azimuth `az` at the sine of elevation `e`: noise
// on a ceiling over the sea, seen in perspective.
fn density(az: f32, e: f32) -> f32 {
    let reach = 1.0 / max(e, 0.015);
    var at = vec2<f32>(sin(az), cos(az)) * reach * u.bake.z + u.bake_seed.xy;
    if (u.bake.w == 1.0) {
        // Stratus: drawn out into layers.
        at = at * vec2<f32>(0.35, 1.6);
    } else if (u.bake.w == 2.0) {
        // Torn: streaked along the wind.
        at = at * vec2<f32>(0.5, 1.3);
    }
    var n = 0.5 * noise(at) + 0.25 * noise(at * 2.03 + 11.7) + 0.125 * noise(at * 4.11 + 3.1);
    n += 0.0625 * noise(at * 8.3 + 5.3) + 0.03 * noise(at * 16.7 + 1.9);
    // Far clouds fade into one layer at the horizon.
    var out = mix(n * 1.03, 0.5 + 0.5 * (u.bake.y - 0.5), smoothstep(10.0, 60.0, reach) * 0.5);
    if (u.bake.w == 3.0) {
        out = max(out, thunderhead(az, e));
    }
    return out;
}

// Rounded heaps over `p`, one to a cell: 1 at each heap's middle, 0
// between them.
fn heaps(p: vec2<f32>) -> f32 {
    let c = floor(p);
    var best = 9.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let g = c + vec2<f32>(f32(x), f32(y));
            let r = p - g - hash22(g);
            best = min(best, dot(r, r));
        }
    }
    return sqrt(max(1.0 - best * 1.6, 0.0));
}

// A thunderhead far off at bearing `bake_seed.z`, its density at `az`,
// `e`: a column boiling up from the horizon, leaning a little downwind and
// heaped in rounded billows, flaring at the top into an anvil, flat on
// top, its underside curving up to fibrous ends drawn out downwind.
fn thunderhead(az: f32, e: f32) -> f32 {
    var off = az - u.bake_seed.z;
    off -= 6.2831853 * round(off / 6.2831853);
    if (abs(off) > 0.75 || e > 0.45) {
        return 0.0;
    }
    let top = 0.33;
    let q = vec2<f32>(off, e);
    let billows = 0.55 * heaps(q * vec2<f32>(8.0, 9.0)) + 0.3 * heaps(q * 17.0 + 5.0) + 0.15 * heaps(q * 36.0 + 2.0);
    let streaks = 0.6 * noise(vec2<f32>(off * 6.0, e * 110.0)) + 0.4 * noise(vec2<f32>(off * 14.0, e * 260.0) + 3.0);
    // The column, widening as it rises and flaring into the anvil.
    let o = off - e * 0.15;
    let rise = clamp(e / top, 0.0, 1.0);
    let flare = pow(smoothstep(0.55, 1.0, rise), 2.0);
    let downwind = select(0.18, 0.5, o > 0.0);
    let width = 0.075 + 0.04 * rise + flare * downwind;
    // Its underside curving up towards the anvil's ends.
    let lift = top - 0.035 - 0.07 * (1.0 - smoothstep(0.0, downwind, abs(o) - 0.06));
    let anvil_under = e - lift;
    let in_anvil = smoothstep(top * 0.7, top * 0.85, e);
    let edge = mix(0.05 * (billows - 0.5), 0.02 * (streaks - 0.5), in_anvil);
    var inside = width + edge - abs(o);
    // Above the column's flare only the anvil is cloud.
    inside = select(inside, min(inside, anvil_under + 0.08 * (1.0 - in_anvil)), abs(o) > 0.12);
    // Flat on top, domed over the column where the updraught overshoots.
    let dome = 0.018 * exp(-o * o / 0.006) * (0.7 + 0.6 * billows);
    inside = min(inside, top + dome + 0.008 * (streaks - 0.5) - e);
    let soft = mix(0.004, 0.015, in_anvil * smoothstep(0.08, 0.3, abs(o)));
    let body = smoothstep(-soft, soft, inside);
    let grain = mix(billows * 0.6, 0.25 + 0.5 * streaks, in_anvil);
    // Thin and fibrous out towards the anvil's ends.
    let thin = 1.0 - 0.12 * in_anvil * smoothstep(0.1, 0.45, abs(o)) * (1.0 - streaks);
    return body * (0.84 + 0.14 * grain) * thin;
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
    let along = clamp(q.y / max(drop.w, 1e-4), 0.0, 1.0) * step(1e-4, drop.w);
    let w = drop.z * (1.0 - 0.65 * along);
    let off = q - vec2<f32>(0.0, along * drop.w);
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

// Green water's line over the glass at `x`, field units.
fn green_line(x: f32) -> f32 {
    let t = u.green.z;
    return u.green.x + 0.04 * sin(x * 7.0 + t * 5.0) + 0.02 * sin(x * 19.0 - t * 8.0);
}

// Green water over the glass: below its frothing line the view is under
// the sea, dim and green, lighter towards the surface with the light
// rippling through it, bubbles rising. `depth` is how far under the line.
fn green_water(col: vec3<f32>, p: vec2<f32>, depth: f32) -> vec3<f32> {
    if (depth < -0.06) {
        return col;
    }
    let t = u.green.z;
    let light = u.foam.rgb;
    // Lighter just under the surface, falling off into the deep.
    let shallow = exp(-max(depth, 0.0) * 2.2);
    let ripple = 0.5 + 0.25 * sin(p.x * 9.0 + depth * 5.0 + t * 1.3) + 0.25 * sin(p.x * 4.0 - depth * 7.0 - t * 0.9);
    let sea = vec3<f32>(0.06, 0.2, 0.15) * light.g * 1.6 * (0.25 + 0.75 * shallow) * (0.8 + 0.4 * ripple);
    var below = mix(col * 0.3, sea, 0.8);
    // Bubbles: a few cells of a coarse grid hold one, rising and swaying.
    let rise = p + vec2<f32>(0.02 * sin(p.y * 13.0 + t * 3.0), -u.green.y * 0.35);
    let grid = rise * 11.0;
    let h = hash22(floor(grid));
    let q = fract(grid) - 0.2 - 0.6 * h;
    let size = 0.05 + 0.12 * h.y;
    let ring = smoothstep(size, size * 0.6, length(q)) - 0.6 * smoothstep(size * 0.7, size * 0.3, length(q));
    below += light * 0.35 * step(0.55, h.x) * ring * shallow;
    // The froth along the line.
    let froth = exp(-depth * depth / 0.0009) * (0.7 + 0.15 * sin(p.x * 23.0 + t * 4.0) + 0.15 * sin(p.x * 41.0 - t * 3.0));
    below = mix(below, light, clamp(froth, 0.0, 1.0));
    return mix(col, below, smoothstep(-0.06, -0.01, depth));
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
    let shown = h >= 1.0 - 0.06 * u.rain.x && dot(p, p) < 1.5 && p.y > u.green.x - 0.1;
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

// The sea and the sky as field point `bent` shows them, in linear light:
// either, or for a drop, which bends the view, whichever is there.
const SEA: i32 = 1;
const SKY: i32 = 2;
const EITHER: i32 = 0;

fn view_at(bent: vec2<f32>, which: i32) -> vec3<f32> {
    let d = ray(bent);
    // The sky once a pixel: straight out, or as the sea reflects it.
    let on_sea = which == SEA || (which == EITHER && d.y < 0.0);
    if (!on_sea) {
        return sky(d, true, bent);
    }
    let water = sea(d);
    return sea_over(water, sky(water.reflects, false, bent));
}

// The sights over `col`, the sea and the sky, as field point `bent` shows
// them: only the band they are in is read.
fn sighted(col: vec3<f32>, bent: vec2<f32>) -> vec3<f32> {
    if (abs(bent.y - u.mist_edge.y) < u.mist_edge.z) {
        let pixel = vec2<f32>(u.frame.x + bent.x * u.frame.z, u.frame.y - bent.y * u.frame.z);
        let sight = textureSampleLevel(sights, baked_sampler, pixel / (2.0 * u.frame.xy), 0.0);
        return col * (1.0 - sight.a) + sight.rgb;
    }
    return col;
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
    let low = drop.xy - drop.z - u.frame.w;
    let high = drop.xy + vec2<f32>(drop.z, drop.z + drop.w) + u.frame.w;
    let at = mix(low, high, side) * u.frame.z / u.frame.xy;
    return DropVarying(vec4<f32>(at, 0.0, 1.0), drop);
}

// The frame again where the drop is, bent, shaded and shining.
@fragment
fn fs_drop(in: DropVarying) -> @location(0) vec4<f32> {
    let drop = drop_at(field_position(in.position.xy, u.frame), in.drop);
    if (drop.shade == 0.0 || inside(in.position.xy) == 0.0) {
        discard;
    }
    return glass(field_position(in.position.xy, u.frame), drop, EITHER);
}

struct MistVarying {
    @builtin(position) position: vec4<f32>,
    // Its colour, encoded.
    @location(0) @interpolate(flat) colour: vec3<f32>,
    // The way out through the glass (`way`).
    @location(1) @interpolate(linear) out_: vec3<f32>,
};

// The mist over the glass: a milky veil in soft billows that drift, thick
// here and thin there, lit through by the sun or the moon behind it; laid
// over the frame and all that is drawn on it. A fan of quads
// (`porthole::RING`) no wider than the mist is.
@vertex
fn vs_mist(@builtin(vertex_index) index: u32, @builtin(instance_index) i: u32) -> MistVarying {
    let p = ring(index, i, 0.0, min(u.mist_edge.x + 0.25, 1.0));
    return MistVarying(round_glass(p), encode(u.mist.rgb).rgb, way(p));
}

@fragment
fn fs_mist(in: MistVarying) -> @location(0) vec4<f32> {
    let p = field_position(in.position.xy, u.frame);
    let t = u.scene_look.w;
    // Two depths of it, drifting apart.
    let far = billows(p * 0.31 + vec2<f32>(t * 0.006, t * 0.002));
    let near = billows(p * 0.62 + vec2<f32>(-t * 0.009, t * 0.005) + far.x * 0.12);
    let body = far.x * 0.6 + near.x * 0.4;
    // How much of it there is here, evenly before a stop; after it, drawn
    // back to its middle, its edge as wide as half the glass.
    let r = length(p) + 0.5 * (body - 0.5);
    let much = u.mist.w * (1.0 - smoothstep(u.mist_edge.x - 0.45, u.mist_edge.x + 0.1, r));
    // The deeper it lies the less comes through; closed over at its height,
    // for the weather to change behind it.
    let cover = 1.0 - exp(-2.3 * much * (0.3 + 1.4 * body)) * (1.0 - smoothstep(0.3, 1.0, much));
    let towards = max(dot(in.out_, u.light.xyz), 0.0);
    let two = towards * towards / dot(in.out_, in.out_);
    let through = two * two;
    let glow = u.light.w * (0.18 * through + 0.4 * through * through * through * through);
    let lit = 0.92 + 0.42 * (body - 0.5) + glow;
    // Near enough the encoding of it.
    return vec4<f32>(in.colour * sqrt(lit), cover);
}

// The billows at `at` (tile units), baked (`fs_bake_mist`).
fn billows(at: vec2<f32>) -> vec4<f32> {
    let uv = (fract(at) * (TILE - 2.0) + 1.0 + MIST_AT) / BAKE_SIZE;
    return textureSampleLevel(baked, baked_sampler, uv, 0.0);
}

// The frame at point `p` of the glass: `which` is there.
fn seen(p: vec2<f32>, which: i32) -> vec4<f32> {
    return glass(p, Drop(vec2<f32>(0.0), 1.0, 0.0), which);
}

// It, seen through `drop`.
fn glass(p: vec2<f32>, drop: Drop, which: i32) -> vec4<f32> {
    // The bevel bends the view a little outwards at the edge.
    var bent = p * (1.0 + 0.05 * smoothstep(0.88, 1.0, length(p)));
    if (DROPS) {
        bent += drop.bend;
    }
    var col: vec3<f32>;
    let green = gale() && (EVENTS & 2u) != 0u;
    var depth = -1.0;
    if (green) {
        depth = green_line(p.x) - p.y;
    }
    if (depth > 0.0) {
        // Under green water only a sixteenth of the view comes through: its
        // light, without what is in it.
        col = u.horizon.rgb;
    } else {
        col = sighted(view_at(bent, which), bent);
    }
    if (rain_shown()) {
        // The wet glass dulls what is behind it.
        col = mix(col, u.horizon.rgb, 0.12 * u.rain.x);
    }
    if (green) {
        col = green_water(col, p, depth);
    }
    if (DROPS) {
        col = col * drop.shade + u.cloud_lit.rgb * 0.6 * drop.shine;
    }
    return encode(col);
}
