// The sight layer: what passes the porthole, drawn before the view each
// frame (`Lens::render_layered`) and read by `fs_main` through the glass.
// Each shape is a quad over the part of the glass it covers, drawn by its
// kind's pipeline into a transparent layer, premultiplied: what it covers,
// and light it adds where its alpha is zero. Poses are all worked out on
// the CPU (`porthole::sights`); a shape's `a` is, for most kinds, its
// anchor on the level glass, how many field units a metre there is, and
// how much haze lies between.

struct SightVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) index: u32,
};

// The quad of shape `i`: two triangles over its area.
@vertex
fn vs_sight(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> SightVarying {
    let r = u.shapes[i].area;
    let high_x = v == 1u || v == 2u || v == 4u;
    let high_y = v == 2u || v == 4u || v == 5u;
    let corner = vec2<f32>(select(r.x, r.z, high_x), select(r.y, r.w, high_y));
    var out: SightVarying;
    out.position = vec4<f32>(corner * u.frame.z / u.frame.x, 0.0, 1.0);
    out.index = i;
    return out;
}

// The pixel in a shape's own metres, from its anchor `a`.
fn local(in: SightVarying, a: vec4<f32>) -> vec2<f32> {
    let p = field_position(in.position.xy, u.frame);
    return (level(p) - a.xy) / a.z;
}

// `colour` covering `alpha` of the pixel, hazed by `haze`, premultiplied.
fn paint(colour: vec3<f32>, alpha: f32, haze: f32) -> vec4<f32> {
    return vec4<f32>(mix(colour, u.horizon.rgb, haze) * alpha, alpha);
}

// How much of a pixel `w` wide a shape covers whose edge is `dist` away
// (negative inside).
fn cover(dist: f32, w: f32) -> f32 {
    return clamp(0.5 - dist / w, 0.0, 1.0);
}

// Where the water under local point `q` (below the waterline) reflects
// from: the point mirrored up, broken by the waves.
fn mirror(q: vec2<f32>) -> vec2<f32> {
    let t = wave_tile(vec2<f32>(q.x * 0.11, q.y * 0.9) + u.wave_shift.zw);
    return vec2<f32>(q.x + t.x * 3.0, -q.y * (1.0 + t.y * 1.5) - 0.2);
}

// What stands on the horizon (`s`: bearing, half its width, height as the
// sine of elevation, kind: below 0.5 an island, below 2 an iceberg,
// tabular to peaked, else a ship hull down), number `i`, at bearing `az`
// and elevation `e`: its colour and how much of the pixel it covers.
fn landmark(s: vec4<f32>, i: f32, az: f32, e: f32) -> vec4<f32> {
    let pixel = u.frame.w * u.optics.x;
    let x = (az - s.x) / s.y;
    if (abs(x) >= 1.0) {
        return vec4<f32>(0.0);
    }
    // Rough along its top: the wave tile's height, read along a line.
    let rough = wave_tile(vec2<f32>(az * 9.0, i * 0.37)).w;
    // Which way the light falls across it (+1 from the right), and how
    // high up it the pixel is.
    let side = sign(u.light.x - s.x);
    let up = clamp(e / max(s.z, 1e-4), 0.0, 1.0);
    // Its face: gullies, crags or facets across it, up and along.
    let face = wave_tile(vec2<f32>(az * 6.0, e * 40.0) + i * 0.29);
    let crag = (face.x * side + 0.5 * face.y) * 2.5;
    var h: f32;
    var colour: vec3<f32>;
    var lamps = 0.0;
    if (s.w < 0.5) {
        // An island: hills, the higher in the middle, wooded and dark
        // against the sky; the slopes turned to the light lit, the others
        // in shade, with the ridges' gullies; hazier down by the water.
        let big = wave_tile(vec2<f32>(az * 2.2, 0.71));
        let small = wave_tile(vec2<f32>(az * 4.7, 0.23));
        let lumps = 0.75 * big.w + 0.25 * small.w;
        let hills = 0.25 + 0.75 * smoothstep(0.25, 0.7, lumps);
        let across = 1.0 - x * x;
        h = s.z * across * (1.6 - 0.6 * across) * hills * (0.9 + 0.1 * rough);
        let slope = (0.75 * big.x + 0.5 * small.x) * side;
        let facing = clamp(0.5 - 3.0 * slope * up - crag, 0.0, 1.0) * u.light.w;
        colour = mix(u.cloud_shade.rgb * 0.3, u.cloud_lit.rgb * 0.55, facing * 0.6);
        colour = mix(colour, u.horizon.rgb, 0.3 + 0.25 * (1.0 - up));
    } else if (s.w < 2.0) {
        // An iceberg, tabular to peaked: white on the side the light
        // falls on, broken by its facets, blue in its shade and at the
        // waterline.
        let peak = mix(1.0, 1.0 - abs(x), s.w - 1.0);
        h = s.z * smoothstep(1.0, 0.75, abs(x)) * peak * (0.8 + 0.2 * rough);
        let lit = clamp(select(0.3, 0.95, x * side > 0.0) - 0.3 * crag, 0.0, 1.0);
        colour = mix(vec3<f32>(0.3, 0.48, 0.6) * u.cloud_lit.rgb, u.cloud_lit.rgb * 1.1, lit * (0.75 + 0.25 * up));
    } else {
        // A ship hull down: a low hull and a block amidships; her lamps
        // at night.
        let hull = select(0.35, 1.0, abs(x - 0.1) < 0.28);
        h = s.z * hull * smoothstep(1.0, 0.9, abs(x));
        colour = u.cloud_shade.rgb * 0.25;
        let lamp = min(abs(x - 0.1), abs(x + 0.7)) * s.y;
        let lamp_h = e - s.z * select(0.4, 1.15, abs(x - 0.1) < 0.1);
        lamps = exp(-(lamp * lamp + lamp_h * lamp_h) / (pixel * pixel * 2.0)) * u.scene_look.z;
    }
    let shown = smoothstep(h + pixel, h - pixel, e);
    return vec4<f32>(colour * shown + vec3<f32>(1.0, 0.85, 0.6) * lamps * 3.0, max(shown, min(lamps, 1.0)));
}

// The landmarks on the horizon, and their reflections broken by the waves:
// `a` the landmark, `b.x` its number.
@fragment
fn fs_sight_scenery(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let d = ray(field_position(in.position.xy, u.frame));
    let az = atan2(d.x, d.z);
    if (d.y >= 0.0) {
        let shape = landmark(s.a, s.b.x, az, d.y);
        return vec4<f32>(mix(shape.rgb, u.horizon.rgb * shape.a, 0.35), shape.a);
    }
    // Broken into bands by the swell: read in angle, wide across and
    // fine down, as far-off water is too fine to read in metres.
    let t = wave_tile(vec2<f32>(az * 6.0, d.y * 120.0) + u.wave_shift.zw);
    let tilt = t.xy * u.waves.y * vec2<f32>(0.4, 0.8);
    let shape = landmark(s.a, s.b.x, az + tilt.x, -d.y + tilt.y);
    let alpha = shape.a * (0.2 + 0.25 * t.w);
    return vec4<f32>(mix(shape.rgb * 0.5, u.water.rgb * alpha, 0.5), alpha);
}

// A bird (`b`: the flap, -1 down to 1 up; the cosine and sine of its bank;
// half its span in metres; `c`: how arched its wings, how broad, how dark
// their tips, and whether it dives, folded, the wings swept back).
@fragment
fn fs_sight_bird(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let p = local(in, s.a);
    let w = u.frame.w / s.a.z;
    let q = vec2<f32>(s.b.y * p.x + s.b.z * p.y, s.b.y * p.y - s.b.z * p.x);
    let half = s.b.w;
    var dist: f32;
    if (s.c.w > 0.5) {
        // Folded into a dart, head down: a long narrow arrow.
        let along = -q.y / half;
        let wide = half * 0.09 * (1.0 - clamp(along, -1.0, 1.0) * 0.6);
        dist = max(abs(q.x) - wide, abs(q.y) - half);
    } else {
        let ax = min(abs(q.x) / half, 1.0);
        // The arm arched, the hand following the flap.
        let centre = half * (s.c.x * ax * (1.0 - ax) * 1.2 + s.b.x * 0.45 * ax * ax);
        let thick = half * mix(0.16, 0.025, ax) * s.c.y;
        dist = max(abs(q.y - centre) - thick, abs(q.x) - half);
        let body = length(vec2<f32>(q.x / 0.28, (q.y + half * 0.02) / 0.09) / half) - 1.0;
        dist = min(dist, body * half * 0.09);
    }
    let alpha = cover(dist, w);
    let tip = smoothstep(0.7, 0.9, abs(q.x) / half) * s.c.z;
    let colour = mix(mix(u.cloud_shade.rgb, u.cloud_lit.rgb, 0.7), u.cloud_shade.rgb * 0.2, tip);
    return paint(colour, alpha, s.a.w);
}

// A fish out of the water (`b`: the cosine and sine of its heading on the
// glass, its length in metres, how far its fins spread), silver-blue,
// glinting.
@fragment
fn fs_sight_fish(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let p = local(in, s.a);
    let w = u.frame.w / s.a.z;
    let q = vec2<f32>(s.b.x * p.x + s.b.y * p.y, s.b.x * p.y - s.b.y * p.x);
    let length_ = s.b.z;
    let body = (length(vec2<f32>(q.x / 0.5, q.y / 0.08) / length_) - 1.0) * length_ * 0.08;
    let span = length_ * 0.5 * s.b.w;
    let fin = max(abs(q.y) - span, abs(q.x - 0.08 * length_) - length_ * 0.16 * (1.0 - abs(q.y) / max(span, 1e-3)));
    let alpha = cover(min(body, fin), w);
    let glint = smoothstep(0.0, 0.05, q.y / length_);
    let colour = mix(u.water.rgb * 3.0, u.cloud_lit.rgb * 1.2, 0.35 + 0.5 * glint);
    return paint(colour, alpha, s.a.w);
}

// Water thrown up (`b`: seconds since, its size in metres, how strong,
// and the kind: 0 rings spreading on the sea, 1 spray thrown up and
// falling, 2 a whale's blow; `c`: how flat the sea looks from here, and a
// seed).
@fragment
fn fs_sight_splash(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let q = local(in, s.a);
    let w = u.frame.w / s.a.z;
    let age = s.b.x;
    let size = s.b.y;
    let foam = mix(u.horizon.rgb, u.cloud_lit.rgb, 0.6) * 1.1;
    if (s.b.w < 0.5) {
        let r = length(vec2<f32>(q.x, q.y / max(s.c.x, 0.02)));
        let reach = size * (0.25 + age * 0.9);
        let band = (r - reach) / (size * 0.12 + w);
        let ring = exp(-band * band) * exp(-age * 0.8) * s.b.z;
        return paint(foam, clamp(ring * 0.7, 0.0, 1.0), s.a.w);
    }
    if (s.b.w > 1.5) {
        // A blow: a column of mist shooting up, spreading and drifting
        // downwind as it fades.
        let rise = size * min(age * 3.0, 1.0);
        let y = q.y;
        let width = size * 0.08 + y * 0.25;
        let x = q.x - y * y * 0.04;
        let across = x / width;
        let column = exp(-across * across) * smoothstep(rise, rise - size * 0.2, y) * step(0.0, y);
        let puff = wave_tile(vec2<f32>(q.x * 0.3, q.y * 0.3 - age * 0.4) + s.c.y).w;
        let mist = mix(u.horizon.rgb, u.cloud_lit.rgb * 1.15, 0.8);
        return paint(mist, clamp(column * (0.7 + puff) * exp(-age * 0.3), 0.0, 0.9) * s.b.z, s.a.w);
    }
    // Spray: drops thrown up and falling, over a white churn.
    var alpha = 0.0;
    for (var j = 0; j < 14; j++) {
        let h = hash22(vec2<f32>(f32(j), s.c.y));
        let v = vec2<f32>((h.x - 0.5) * 1.6, 0.6 + h.y * 1.4) * size;
        let at = vec2<f32>(v.x * age, v.y * age - 4.9 * age * age * size / 3.0);
        let r = length(q - at) / (size * 0.07 + w);
        alpha += exp(-r * r) * step(-0.1, at.y);
    }
    let churn = length(vec2<f32>(q.x / (size * 0.8), q.y / (size * 0.25)));
    let broken = wave_tile(q / size * 0.6 + s.c.y).w;
    alpha += smoothstep(1.0, 0.1, churn) * broken * 0.6 * exp(-age * 2.5);
    return paint(foam, clamp(alpha * s.b.z, 0.0, 1.0), s.a.w);
}

// A ship's shape at `q` (metres, from her waterline amidships, her bow to
// +x) of kind `kind` (0 a barque under sail, 1 a steamer, 2 a trawler),
// `length` long; with `smoke` the seconds her plume has drifted: its
// colour and how much of the pixel `w` wide it covers.
fn ship_shape(q: vec2<f32>, kind: f32, length_: f32, smoke: f32, w: f32) -> vec4<f32> {
    let x = q.x;
    let y = q.y;
    let end = length_ * 0.5;
    var freeboard = length_ * 0.07;
    if (kind > 1.5) {
        freeboard = length_ * 0.12;
    }
    // The hull, her bow raked forward.
    var dist = max(max(-y, y - freeboard), max(-x - end, x - (end - (freeboard - y) * 0.8)));
    let dark = u.cloud_shade.rgb * 0.22;
    var colour = dark;
    var top = 1e3;
    if (kind < 0.5) {
        // Three masts, each with three courses of sail, narrower aloft.
        for (var m = 0; m < 3; m++) {
            let mx = (f32(m) - 1.0) * length_ * 0.29;
            let height = length_ * select(0.68, 0.72, m == 1);
            let mast = max(abs(x - mx) - 0.25, max(-y, y - height));
            dist = min(dist, mast);
            let low = freeboard + 2.0;
            let step_ = (height - low - 2.0) / 3.0;
            for (var k = 0; k < 3; k++) {
                let y0 = low + f32(k) * step_ + 0.5;
                let half = length_ * 0.12 * (1.0 - 0.22 * f32(k));
                let sail = max(abs(x - mx) - half * (1.0 - 0.1 * (y - y0) / step_), max(y0 - y, y - (y0 + step_ - 1.0)));
                top = min(top, sail);
            }
        }
    } else if (kind < 1.5) {
        // A bridge and cabins amidships, a funnel abaft them.
        let house = max(abs(x - length_ * 0.08) - length_ * 0.16, max(-y, y - freeboard * 2.1));
        let funnel = max(abs(x + length_ * 0.05) - length_ * 0.03, max(-y, y - freeboard * 3.3));
        dist = min(dist, min(house, funnel));
        // Smoke streaming aft from it, thinning.
        let back = -(x + length_ * 0.05);
        if (back > -2.0) {
            let rise = freeboard * 3.3 + back * 0.12;
            let spread = 1.5 + back * 0.15;
            let puff = wave_tile(vec2<f32>(back * 0.02 + smoke * 0.01, y * 0.03)).w;
            let fall = (y - rise) / spread;
            // Gone by the end of her quad, 1.65 lengths aft.
            let plume = exp(-fall * fall) * exp(-back / (length_ * 1.5)) * smoothstep(-2.0, 2.0, back)
                * smoothstep(length_ * 1.6, length_ * 1.1, back);
            let alpha = clamp(plume * (0.5 + puff), 0.0, 1.0) * 0.6;
            let hull = cover(dist, w);
            let smoke_colour = mix(u.cloud_shade.rgb, u.horizon.rgb, 0.4);
            return vec4<f32>(mix(smoke_colour, dark, hull), max(hull, alpha));
        }
    } else {
        // A wheelhouse forward, a mast, and the gantry at her stern.
        let house = max(abs(x - length_ * 0.18) - length_ * 0.12, max(-y, y - freeboard * 2.3));
        let mast = max(abs(x - length_ * 0.25) - 0.15, max(-y, y - length_ * 0.55));
        let gantry = max(abs(abs(x + length_ * 0.4) - length_ * 0.04) - 0.2, max(-y, y - length_ * 0.36));
        dist = min(dist, min(house, min(mast, gantry)));
    }
    let hull = cover(dist, w);
    let sails = cover(top, w);
    colour = mix(colour, mix(u.cloud_shade.rgb, u.cloud_lit.rgb * 1.05, 0.75), sails * (1.0 - hull));
    return vec4<f32>(colour, max(hull, sails));
}

// A lamp's glow at `q`, `at` it, `size` across.
fn lamp(q: vec2<f32>, at: vec2<f32>, size: f32) -> f32 {
    let r = (q - at) / size;
    return exp(-dot(r, r));
}

// A ship passing (`b`: which way she goes, +1 to the right; how much her
// lamps show; her length in metres; seconds; `c.x`: her kind), with her
// reflection under her.
@fragment
fn fs_sight_ship(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    var q = local(in, s.a);
    let w = u.frame.w / s.a.z;
    q.x *= s.b.x;
    let length_ = s.b.z;
    let below = q.y < 0.0;
    let at = select(q, mirror(q), below);
    let shape = ship_shape(at, s.c.x, length_, s.b.w, w);
    // Her lamps at night: the masthead's and the stern's white, and the
    // sidelight we see, green to starboard as she goes right.
    var glow = vec3<f32>(0.0);
    if (s.b.y > 0.0) {
        let trawler = s.c.x > 1.5;
        let freeboard = length_ * select(0.07, 0.12, trawler);
        let mast = vec2<f32>(length_ * select(0.29, 0.25, trawler), length_ * select(0.62, 0.55, trawler));
        let size = max(w * 1.5, 0.35);
        let white = lamp(at, mast, size) + lamp(at, vec2<f32>(-length_ * 0.48, freeboard + 1.0), size);
        let side = lamp(at, vec2<f32>(length_ * 0.3, freeboard + 1.0), size);
        let colour = select(vec3<f32>(1.0, 0.15, 0.1), vec3<f32>(0.2, 1.0, 0.4), s.b.x > 0.0);
        glow = (vec3<f32>(1.0, 0.9, 0.7) * white + colour * side) * s.b.y * 2.0;
    }
    var alpha = shape.a;
    var colour = shape.rgb;
    if (below) {
        alpha *= 0.45;
        colour = mix(colour, u.water.rgb, 0.4);
        glow *= 0.4;
    }
    return vec4<f32>(mix(colour, u.horizon.rgb, s.a.w) * alpha + glow * (1.0 - s.a.w), alpha);
}

// A streak of light (`a`: its head and its tail on the level glass; `b`:
// its width there, how bright, how far gone; `c`: its colour): a meteor,
// or a fish darting through the glowing wake. It adds light, covering
// nothing.
@fragment
fn fs_sight_streak(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let p = level(field_position(in.position.xy, u.frame));
    let head = s.a.xy;
    let tail = s.a.zw;
    let near = segment(p, tail, head);
    let off = near.x / s.b.x;
    let light = exp(-off * off) * near.y * near.y * s.b.y * (1.0 - s.b.z);
    let r = length(p - head) / (s.b.x * 1.3);
    return vec4<f32>(s.c.rgb * (light + exp(-r * r) * s.b.y * (1.0 - s.b.z)), 0.0);
}

// How far `p` is from the segment from `a` to `b`, and how far along it
// (0 to 1) its nearest point is.
fn segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    let along = b - a;
    let t = clamp(dot(p - a, along) / max(dot(along, along), 1e-8), 0.0, 1.0);
    return vec2<f32>(length(p - a - along * t), t);
}

// Lightning far off (`a`: where the bolt meets the horizon and where it
// leaves the cloud, on the level glass; `b`: a seed, how bright the flash
// lighting the cloud, how bright the bolt, its width): a forked line and
// the glow round it. It adds light, covering nothing.
@fragment
fn fs_sight_bolt(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let p = level(field_position(in.position.xy, u.frame));
    let base = s.a.xy;
    let top = s.a.zw;
    let spread = length(top - base);
    // The clouds over the horizon lit from inside: wide and low, cut off
    // by the sea.
    let r = (p - top) / vec2<f32>(spread * 2.0, spread * 0.7);
    let cloud = wave_tile(p / spread * vec2<f32>(0.25, 0.6) + s.b.x).w;
    let glow = exp(-dot(r, r)) * s.b.y * (0.3 + cloud) * smoothstep(base.y, base.y + spread * 0.1, p.y);
    var near = 1e3;
    var last = top;
    for (var k = 1; k <= 7; k++) {
        let f = f32(k) / 7.0;
        let jitter = (hash21(vec2<f32>(f32(k), s.b.x)) - 0.5) * spread * 0.35 * (1.0 - abs(f - 0.5));
        let to = mix(top, base, f) + vec2<f32>(select(jitter, 0.0, k == 7), 0.0);
        near = min(near, segment(p, last, to).x);
        last = to;
    }
    let n = near / s.b.w;
    let bolt = exp(-n * n) * s.b.z;
    return vec4<f32>(vec3<f32>(0.75, 0.8, 1.0) * (bolt * 2.0 + glow * 0.5), 0.0);
}

// How far `p` is outside the triangle `a`, `b`, `c` (negative inside),
// near enough for an edge's soft cover.
fn triangle(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, c: vec2<f32>) -> f32 {
    let turn = sign((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x));
    var out = -1e3;
    let corners = array<vec2<f32>, 3>(a, b, c);
    for (var k = 0; k < 3; k++) {
        let from_ = corners[k];
        let to = corners[(k + 1) % 3];
        let edge = normalize(to - from_);
        out = max(out, turn * (edge.y * (p.x - from_.x) - edge.x * (p.y - from_.y)));
    }
    return out;
}

// A back breaking the surface (`b`: its length in metres, how far along
// its arc it has come, from its head just out at 0 to its tail just in at
// 1, how high the arc rises for its length, how far its flukes are lifted;
// `c`: which way it goes, +1 to the right, how dark it is, its fin's height
// for its length, how deep it swims for its length): a dolphin leaping or a whale rolling, its flukes raised
// as it dives. Only what is out of the water is drawn.
@fragment
fn fs_sight_back(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    var q = local(in, s.a);
    let w = u.frame.w / s.a.z;
    q.x *= s.c.x;
    let length_ = s.b.x;
    let chord = length_ * 1.6;
    let height = s.b.z * length_;
    let head = -chord * 0.5 + s.b.y * (chord + length_);
    let along = (head - q.x) / length_;
    let arc = height * (1.0 - pow(q.x / (chord * 0.5), 2.0)) - s.c.w * length_;
    var dist = 1e3;
    if (along > 0.0 && along < 1.0) {
        // Stouter the higher it leaps, so a breaching whale shows its bulk.
        let thick = length_ * (0.075 + 0.06 * s.b.z) * sqrt(sin(3.14159 * (along * 0.94 + 0.03)));
        dist = abs(q.y - arc) - thick;
    }
    // The fin on its back, swept aft.
    let fin_at = head - length_ * 0.5;
    let fin_base = height * (1.0 - pow(fin_at / (chord * 0.5), 2.0)) + length_ * (0.07 - s.c.w);
    dist = min(dist, triangle(
        q,
        vec2<f32>(fin_at + length_ * 0.08, fin_base - length_ * 0.02),
        vec2<f32>(fin_at - length_ * 0.08, fin_base - length_ * 0.02),
        vec2<f32>(fin_at - length_ * 0.1, fin_base + s.c.z * length_),
    ));
    // The flukes, lifted on the tail stock as it dives.
    if (s.b.w > 0.0) {
        let tail = head - length_;
        let lift = s.b.w * length_ * 0.4;
        let stock = max(abs(q.x - tail) - length_ * 0.03, max(-q.y, q.y - lift));
        let blade = triangle(
            q,
            vec2<f32>(tail, lift - length_ * 0.04),
            vec2<f32>(tail - length_ * 0.24, lift + length_ * 0.12),
            vec2<f32>(tail + length_ * 0.24, lift + length_ * 0.12),
        );
        dist = min(dist, min(stock, blade));
    }
    let alpha = cover(dist, w) * smoothstep(-w, w, q.y);
    // Shining wet along the top of its back, not up its fin.
    let over = q.y - arc;
    let wet = smoothstep(length_ * 0.02, length_ * 0.06, over) * (1.0 - smoothstep(length_ * 0.07, length_ * 0.1, over));
    let body = mix(u.cloud_shade.rgb * 0.6, u.cloud_shade.rgb * 0.12, s.c.y);
    let colour = body + u.cloud_lit.rgb * 0.25 * wet;
    return paint(colour, alpha, s.a.w);
}

// Ice floating close by with figures on it (`b`: half its length in
// metres; 0 seals or 1 penguins; how far one has slid off it, 0 to 1,
// below 0 none; a seed).
@fragment
fn fs_sight_floe(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let q = local(in, s.a);
    let w = u.frame.w / s.a.z;
    let half = s.b.x;
    let top = 0.5 + 0.12 * hash21(vec2<f32>(floor(q.x * 1.5), s.b.w));
    let floe = max(abs(q.x) - half * (1.0 - 0.06 * hash21(vec2<f32>(floor(q.y * 3.0), s.b.w))), max(-q.y - 0.1, q.y - top));
    var alpha = cover(floe, w);
    let face = smoothstep(top - 0.25, top - 0.05, q.y);
    var colour = mix(vec3<f32>(0.35, 0.55, 0.65) * u.cloud_lit.rgb, u.cloud_lit.rgb * 1.1, face);
    for (var j = 0; j < 5; j++) {
        let h = hash22(vec2<f32>(f32(j), s.b.w));
        var x = (h.x - 0.5) * 1.5 * half;
        var y = 0.55;
        if (j == 0 && s.b.z >= 0.0) {
            // The one going in: along to the edge and down.
            x = mix(x, half + 0.8, min(s.b.z * 1.4, 1.0));
            y -= max(s.b.z - 0.7, 0.0) * 3.0;
        }
        var figure: f32;
        var dark = u.cloud_shade.rgb * 0.2;
        if (s.b.y < 0.5) {
            figure = (length(vec2<f32>((q.x - x) / 0.85, (q.y - y - 0.2) / 0.22)) - 1.0) * 0.22;
            dark = mix(u.cloud_shade.rgb * 0.35, u.cloud_lit.rgb * 0.3, 0.3);
        } else {
            let body = (length(vec2<f32>((q.x - x) / 0.16, (q.y - y - 0.33) / 0.33)) - 1.0) * 0.16;
            let head = length(q - vec2<f32>(x, y + 0.72)) - 0.09;
            figure = min(body, head);
            // A white front, towards one side or the other.
            let front = select(-1.0, 1.0, h.y > 0.5);
            dark = select(dark, u.cloud_lit.rgb * 0.95, (q.x - x) * front > 0.02 && q.y < y + 0.6);
        }
        let shown = cover(figure, w) * smoothstep(-w, w, q.y);
        colour = mix(colour, dark, shown);
        alpha = max(alpha, shown);
    }
    return paint(colour, alpha, s.a.w);
}

// A halo 22° round the sun with sun dogs either side of it, at its
// height (`a`: the sun, how strong): red on the inside, paling outwards;
// the dogs bright, with white tails away from the sun. It adds light,
// covering nothing.
@fragment
fn fs_sight_halo(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let d = ray(field_position(in.position.xy, u.frame));
    let angle = acos(clamp(dot(d, s.a.xyz), -1.0, 1.0));
    let out = angle - 0.384;
    let hue = mix(vec3<f32>(1.0, 0.45, 0.25), vec3<f32>(0.85, 0.92, 1.0), clamp(out / 0.03 + 0.3, 0.0, 1.0));
    let ring = exp(-out * out / 0.0002) * 0.1 + smoothstep(0.0, 0.08, out) * exp(-out / 0.1) * 0.04;
    let height = (d.y - s.a.y) / 0.012;
    let dog = exp(-height * height) * (exp(-max(out, 0.0) / 0.04) * smoothstep(-0.012, 0.0, out)) * 0.6;
    // Faded out short of the quad, which ends 0.48 off the sun.
    let low = smoothstep(-0.01, 0.03, d.y) * smoothstep(0.09, 0.05, out);
    return vec4<f32>(hue * (ring + dog) * u.cloud_lit.rgb * s.a.w * low, 0.0);
}

// A waterspout from the cloud base to the sea (`b`: its height in metres,
// how far it has come down, 0 to 1, seconds, a seed): a twisting grey
// funnel, widening into the cloud, spray thrown up where it touches.
@fragment
fn fs_sight_spout(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let q = local(in, s.a);
    let w = u.frame.w / s.a.z;
    let h = s.b.x;
    let y = q.y / h;
    let x = q.x - h * (0.05 * sin(y * 2.5 + s.b.z * 0.15 + s.b.w) * y * (1.0 - y) * 4.0 + 0.08 * y * y);
    let width = h * (0.02 + 0.12 * y * y * y);
    let swirl = wave_tile(vec2<f32>(x / width * 0.2, y * 3.0 - s.b.z * 0.3) + s.b.w).w;
    let lowered = smoothstep(1.0 - s.b.y - 0.05, 1.0 - s.b.y, y) * step(y, 1.0);
    let funnel = cover(abs(x) - width, w) * lowered * (0.65 + 0.3 * swirl);
    let touch = smoothstep(0.9, 1.0, s.b.y);
    let foot = length(vec2<f32>(q.x / (h * 0.07), q.y / (h * 0.035)));
    let churn = wave_tile(q / h * 4.0 + vec2<f32>(s.b.z * 0.1, s.b.w)).w;
    let spray = smoothstep(1.0, 0.3, foot) * touch * (0.3 + 0.5 * churn) * step(0.0, q.y);
    let colour = mix(u.cloud_shade.rgb * 0.8, mix(u.horizon.rgb, u.cloud_lit.rgb, 0.5), spray / max(funnel + spray, 1e-3));
    return paint(colour, max(funnel, spray), s.a.w);
}

// The green flash (`b`: how strong): the last sliver of the setting sun,
// or the first of the rising, turned green for a second.
@fragment
fn fs_sight_flash(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let d = ray(field_position(in.position.xy, u.frame));
    let angle = acos(clamp(dot(d, u.sun.xyz), -1.0, 1.0));
    let r = u.sun.w;
    let above = smoothstep(-0.0005, 0.0015, d.y);
    let disc = smoothstep(r * 1.2, r * 0.9, angle) * above * s.b.x;
    // Fading out by the edge of its quad, three radii out.
    let glow = exp(-angle / (r * 2.5)) * smoothstep(r * 3.0, r * 1.5, angle) * 0.6 * above * s.b.x;
    return vec4<f32>(vec3<f32>(0.3, 1.0, 0.4) * (disc + glow), disc);
}

// A bottle afloat, its neck corked (`b`: the cosine and sine of its tilt,
// how high it bobs in metres, a seed): dark green glass, mostly under, a glint along it.
@fragment
fn fs_sight_bottle(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let q = local(in, s.a);
    let w = u.frame.w / s.a.z;
    let c = s.b.x;
    let sn = s.b.y;
    let y = q.y - s.b.z;
    let r = vec2<f32>(c * q.x + sn * y, c * y - sn * q.x);
    let body = length(max(abs(r - vec2<f32>(-0.05, 0.0)) - vec2<f32>(0.13, 0.0), vec2<f32>(0.0))) - 0.045;
    let neck = length(max(abs(r - vec2<f32>(0.15, 0.0)) - vec2<f32>(0.05, 0.0), vec2<f32>(0.0))) - 0.016;
    let cork = length(max(abs(r - vec2<f32>(0.215, 0.0)) - vec2<f32>(0.015, 0.0), vec2<f32>(0.0))) - 0.018;
    let glass = cover(min(body, neck), w);
    let plug = cover(cork, w);
    let ripple = 0.008 * sin(q.x * 40.0 + s.b.w);
    let afloat = mix(0.25, 1.0, smoothstep(-w, w, q.y - ripple));
    let glint = smoothstep(0.02, 0.04, r.y) * smoothstep(0.05, 0.035, r.y) * 0.8;
    let green = vec3<f32>(0.08, 0.3, 0.16) * u.cloud_lit.rgb + u.cloud_lit.rgb * glint;
    let colour = mix(green, vec3<f32>(0.45, 0.3, 0.15) * u.cloud_lit.rgb, plug);
    return paint(colour, max(glass * 0.85, plug) * afloat, s.a.w);
}

// The sun eclipsed (`a`: where it is on the level glass, how far off its
// middle the moon's is in its radii, how dark it is; `b.x`: a seed): the moon
// black over it, and once it is covered the corona streaming off it, pink
// flames at its limb, and the last bead of sun flaring as it goes and comes.
@fragment
fn fs_sight_eclipse(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let r0 = u.sun.w / u.optics.x;
    let q = (level(field_position(in.position.xy, u.frame)) - s.a.xy) / r0;
    let r = length(q);
    let w = u.frame.w / r0;
    let moon_at = vec2<f32>(s.a.z, 0.25 * s.a.z);
    let m = length(q - moon_at);
    let dark = s.a.w;
    let whole = smoothstep(0.8, 1.0, dark);
    // Over the sun only, until the sky is dark enough to show it by the
    // corona round it.
    let moon = cover(m - 1.05, w * 1.5);
    let hides = moon * max(cover(r - 1.03, w * 1.5), whole);
    var light = vec3<f32>(0.0);
    if (dark > 0.0) {
        let way = q / max(r, 1e-3);
        // Streamers: long at the sun's equator, short plumes at its poles.
        let fine = wave_tile(way * 0.31 + s.b.x).w;
        let broad = wave_tile(way * 0.12 + s.b.x * 1.7).w;
        let equator = way.x * way.x;
        let reach = 0.55 + 1.5 * equator * broad + 0.9 * fine * fine;
        let off = max(r - 1.0, 0.0);
        let inner = exp(-off * 5.0) * 1.6;
        let outer = exp(-off / reach) * (0.35 + 0.65 * fine);
        // Gone by the edge of its quad.
        let fade = smoothstep(8.8, 5.0, r);
        light = vec3<f32>(0.80, 0.88, 1.0) * (inner + outer) * fade * 0.9 * whole;
        let flame = smoothstep(0.62, 0.8, fine) * exp(-off * 16.0);
        light += vec3<f32>(1.0, 0.16, 0.3) * flame * 2.0 * whole;
        // The diamond, where the sun's limb is last and first uncovered.
        let bead = exp(-pow((abs(s.a.z) - 0.1) / 0.09, 2.0)) * step(0.002, abs(s.a.z));
        let at = q + normalize(vec2<f32>(sign(s.a.z), 0.25 * sign(s.a.z)) + vec2<f32>(1e-5, 0.0));
        let d2 = dot(at, at);
        let rays = exp(-abs(at.y) * 9.0) * exp(-abs(at.x) * 0.8) + exp(-abs(at.x) * 9.0) * exp(-abs(at.y) * 0.8);
        light += vec3<f32>(1.0, 0.96, 0.9) * bead * (exp(-d2 * 6.0) * 9.0 + exp(-sqrt(d2) * 1.4) * 0.8 + rays * 0.9) * fade;
    }
    // The bead shines past the moon's edge; the corona is behind it.
    return vec4<f32>(light * (1.0 - hides * 0.985) + u.zenith.rgb * 0.5 * hides, hides);
}

// A great comet (`a`: its head on the level glass and which way its tails
// go; `b`: how long they are, a seed). It adds light, covering nothing.
@fragment
fn fs_sight_comet(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let p = level(field_position(in.position.xy, u.frame)) - s.a.xy;
    let along = dot(p, s.a.zw) / s.b.x;
    let across = (p.x * s.a.w - p.y * s.a.z) / s.b.x;
    let r = length(p);
    let shown = u.zenith.w;
    // Its head: a hard bright point in a green-blue glow.
    let core = exp(-r * r / 0.00005) * 3.0 + exp(-r / 0.012) * 0.9 + exp(-r / 0.045) * 0.22;
    var light = vec3<f32>(0.75, 0.95, 0.92) * core;
    if (along > -0.05) {
        let l = max(along, 0.0);
        // The gas tail: narrow, straight, in knots and strands blown along it.
        let strand = wave_tile(vec2<f32>(across * 5.0 / (0.12 + l), l * 0.5 - u.scene_look.w * 0.004) + s.b.y).w;
        let gas_wide = 0.010 + 0.075 * l;
        let g = across / gas_wide;
        let gas = exp(-g * g) * exp(-l * 1.9) * (0.35 + 0.95 * strand);
        // The dust tail: broad, curving off behind, in faint bands.
        let bend = across - 0.42 * l * l - 0.02 * l;
        let dust_wide = 0.012 + 0.21 * l;
        let d = bend / dust_wide;
        let band = wave_tile(vec2<f32>(d * 0.22, l * 0.12) + s.b.y * 1.3).w;
        let dust = exp(-d * d * select(1.0, 2.6, d < 0.0)) * exp(-l * 2.3) * (0.6 + 0.5 * band);
        let from_head = smoothstep(-0.02, 0.02, along);
        // Gone by the end of its quad.
        let end = smoothstep(1.02, 0.7, l);
        light += (vec3<f32>(0.22, 0.48, 1.0) * gas * 0.62 + vec3<f32>(1.0, 0.86, 0.62) * dust * 0.42) * from_head * end;
    }
    let sky = smoothstep(0.0, 0.1, p.y + s.a.y - level(vec2<f32>(0.0)).y + 0.25);
    return vec4<f32>(light * shown * sky, 0.0);
}

// The colours of a rainbow, `t` from its red edge (0) to its violet (1).
fn spectrum(t: f32) -> vec3<f32> {
    let a = (vec3<f32>(t) - vec3<f32>(0.18, 0.46, 0.76)) / vec3<f32>(0.2, 0.2, 0.17);
    let c = exp(-a * a);
    let v = (t - 0.98) / 0.12;
    return c + vec3<f32>(0.35, 0.0, 0.15) * exp(-v * v);
}

// A double rainbow (`a`: the point it is round, how strong; `b.x`: a seed):
// the bright bow, red outside, the sky paler within it; the faint one round
// it the other way about, the sky between them darker. It fades where the
// rain it stands in is thin, and a little way down over the sea.
@fragment
fn fs_sight_bow(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let d = ray(field_position(in.position.xy, u.frame));
    let angle = acos(clamp(dot(d, s.a.xyz), -1.0, 1.0));
    let first = (0.752 - angle) / 0.052;
    let second = (angle - 0.872) / 0.075;
    let rain = 0.55 + 0.6 * wave_tile(vec2<f32>(d.x * 0.35, d.y * 0.5) + s.b.x - u.rain.y * 0.002).w;
    let low = smoothstep(-0.055, 0.03, d.y);
    let strong = s.a.w * low * rain;
    let light = spectrum(first) * 0.42 + spectrum(second) * 0.13
        + vec3<f32>(0.10, 0.10, 0.095) * smoothstep(0.9, 1.3, first) * exp(-max(first - 1.0, 0.0) * 0.22);
    // Alexander's dark band, between the two.
    let between = smoothstep(0.75, 0.77, angle) * smoothstep(0.875, 0.855, angle);
    return vec4<f32>(light * u.cloud_lit.rgb * strong * 1.5, between * 0.16 * strong);
}

// The sun's shafts (`a`: the rift they fan out from and the horizon's
// height, on the level glass, how strong; `b`: a seed, seconds): bright and
// dark by their bearing from the rift, and where they come down, the sea
// shining.
@fragment
fn fs_sight_beams(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let p = level(field_position(in.position.xy, u.frame));
    let down = max(s.a.y - p.y, 0.05);
    // Where the shaft through here meets the horizon.
    let slope = (p.x - s.a.x) / down;
    let t = s.b.y;
    let broad = wave_tile(vec2<f32>(slope * 0.42 + t * 0.0016, 0.31) + s.b.x).w;
    let fine = wave_tile(vec2<f32>(slope * 1.3 - t * 0.0023, 0.77) + s.b.x).w;
    let shaft = smoothstep(0.46, 0.80, broad * 0.72 + fine * 0.28);
    let spread = exp(-slope * slope * 1.3);
    let gold = mix(vec3<f32>(1.0, 0.84, 0.58), u.cloud_lit.rgb / max(u.cloud_lit.g, 1e-3), 0.25) * u.cloud_lit.g;
    let over = p.y - s.a.z;
    var light = 0.0;
    if (over >= 0.0) {
        // Brightest up in the rift, dimming down through the air.
        light = shaft * spread * (0.30 + 0.45 * smoothstep(0.0, 1.0, over)) + spread * exp(-down * 3.2) * 0.9;
    } else {
        // The light lying on the sea: a bright line far off, breaking into
        // sparkle nearer.
        let near = -over;
        let glitter = wave_tile(vec2<f32>(p.x * 1.6, near * 9.0) + u.wave_shift.zw).w;
        let sparkle = smoothstep(0.45, 0.8, glitter);
        light = shaft * spread * (0.95 * exp(-near * 9.0) + 1.1 * sparkle * exp(-near * 5.0));
    }
    return vec4<f32>(gold * light * s.a.w, 0.0);
}

// A volcano in eruption on the horizon (`a`: its bearing, half its width in
// radians, its height as the sine of an elevation, seconds; `b.x`: a seed),
// and all of it again in the sea.
@fragment
fn fs_sight_volcano(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let d = ray(field_position(in.position.xy, u.frame));
    let t = s.a.w;
    var az = bearing(d);
    var e = d.y;
    let below = e < 0.0;
    var broken = 1.0;
    if (below) {
        // Broken into bands by the swell, longer and fainter nearer by.
        let swell = wave_tile(vec2<f32>(az * 5.0, e * 60.0) + u.wave_shift.zw);
        az += swell.x * u.waves.y * 0.5;
        e = max(-e * 1.15 + swell.y * u.waves.y * 0.6, 0.0);
        broken = (0.15 + 0.75 * smoothstep(0.35, 0.75, swell.w)) * exp(d.y * 5.0);
    }
    let h = s.a.z;
    let x = (az - s.a.x) / s.a.y;
    let ax = abs(x);
    // Its flanks, steepening to a broken crater.
    let rough = wave_tile(vec2<f32>(az * 5.0, 0.4) + s.b.x).w;
    let flank = h * (exp(-ax * 3.4) - 0.034) * 1.1 * (0.93 + 0.14 * rough);
    let top = min(flank, h * (0.86 + 0.05 * rough));
    let pixel = u.frame.w * u.optics.x;
    let cone = smoothstep(top + pixel, top - pixel, e) * step(ax, 1.0);
    let vent = vec2<f32>(az - s.a.x, e - h * 0.84);
    let beat = 0.8 + 0.2 * sin(t * 1.9) * sin(t * 0.73 + 1.0);

    // The ash: a column off the crater, spreading and leaning downwind.
    let up = max(vent.y, 0.0);
    let lean = vent.x - up * up * 1.1 - up * 0.10;
    let wide = 0.018 + up * 0.30;
    let puffs = wave_tile(vec2<f32>(lean * 2.3, up * 2.0 - t * 0.012) + s.b.x).w;
    let billow = wave_tile(vec2<f32>(lean * 5.5 + 0.3, up * 5.0 - t * 0.022) + s.b.x).w;
    let edge = abs(lean) / (wide * (0.62 + 0.75 * puffs));
    var ash = smoothstep(1.05, 0.55, edge) * smoothstep(-0.004, 0.012, vent.y) * smoothstep(0.42, 0.22, up);
    ash *= 0.94;
    // Lit red from below, where the billows turn down to the fire.
    let under = exp(-up * 9.0) * (0.25 + 1.2 * billow * billow) * beat;
    var colour = u.horizon.rgb * 0.35 + vec3<f32>(0.012, 0.011, 0.012)
        + vec3<f32>(1.0, 0.24, 0.05) * under * 0.75;
    // Lightning in it, now and then.
    let strike = floor(t * 1.7);
    let flash = step(0.86, hash21(vec2<f32>(strike, s.b.x))) * exp(-fract(t * 1.7) * 6.0);
    let struck = vec2<f32>(lean - (hash21(vec2<f32>(strike, 3.0)) - 0.5) * 0.08, up - 0.10 - 0.1 * hash21(vec2<f32>(strike, 7.0)));
    colour += vec3<f32>(0.6, 0.62, 1.0) * flash * exp(-dot(struck, struck) * 500.0) * (0.3 + billow) * 1.2;

    // The mountain, black, its lava running down it in channels that wander
    // and join, brightest from the crater.
    let depth = clamp(1.0 - e / (h * 0.86), 0.0, 1.0);
    let wander = wave_tile(vec2<f32>(x * 0.45, e * 5.0) + s.b.x * 1.9);
    let channel = x / (0.05 + 0.55 * depth) + (wander.w - 0.5) * 1.5;
    let a = abs(channel + 0.28) / (0.045 + 0.02 * wander.z);
    let b = abs(channel - 0.42) / 0.035;
    let c = abs(channel - 0.02 - 0.5 * depth) / 0.028;
    let flow = exp(-a * a) + 0.8 * exp(-b * b) * smoothstep(0.95, 0.6, depth) + 0.7 * exp(-c * c) * smoothstep(0.75, 0.45, depth);
    let run = 0.65 + 0.5 * wave_tile(vec2<f32>(x * 1.7, e * 16.0 + t * 0.02) + s.b.x).w;
    let lava = flow * run * (1.0 - 0.55 * depth);
    let rock = u.horizon.rgb * 0.12 + vec3<f32>(0.5, 0.10, 0.02) * exp(-depth * 3.5) * 0.12 * beat;
    let mountain = rock + vec3<f32>(1.0, 0.27, 0.04) * lava * 2.4 + vec3<f32>(1.0, 0.75, 0.3) * lava * lava * 1.3;

    // The fountain: jets of fire thrown up out of it and falling back.
    let spray = wave_tile(vec2<f32>(vent.x * 9.0, vent.y * 4.5 - t * 0.30) + s.b.x).w;
    let jet_wide = 0.0055 + up * 0.20;
    let jet = exp(-vent.x * vent.x / (jet_wide * jet_wide)) * exp(-up * 22.0 / beat) * smoothstep(-0.02, 0.0, vent.y);
    let fire = jet * (0.45 + 1.5 * smoothstep(0.35, 0.7, spray));
    let glow = exp(-length(vent * vec2<f32>(1.0, 0.8)) * 15.0) * 0.55 * beat;

    var alpha = max(ash, cone);
    var light = mix(colour * ash, mountain, cone);
    light += (vec3<f32>(1.0, 0.36, 0.07) * fire * 3.6 + vec3<f32>(1.0, 0.8, 0.4) * fire * fire * 3.0) * (1.0 - cone);
    light += vec3<f32>(1.0, 0.26, 0.06) * glow;
    // Hazed a little, its far foot most.
    let haze = 0.22 * exp(-e * 22.0);
    light = mix(light, u.horizon.rgb * alpha, haze);
    // Gone by the sides of its quad.
    let side = smoothstep(1.24, 1.0, ax);
    if (below) {
        return vec4<f32>(light * broken * 0.75, alpha * broken * 0.4) * side;
    }
    return vec4<f32>(light, alpha) * side;
}

// The Flying Dutchman (`a`: her waterline amidships and field units a metre;
// `b`: which way she goes, how much of her shows, her length, seconds; `c.x`:
// a seed): a barque in tatters, all alight with a cold green light, wisps of
// it streaming aft, and its shine on the water.
@fragment
fn fs_sight_ghost(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    var q = local(in, s.a);
    let w = u.frame.w / s.a.z;
    q.x *= s.b.x;
    let length_ = s.b.z;
    let t = s.b.w;
    let below = q.y < 0.0;
    let at = select(q, mirror(q), below);
    // Wavering, as if seen through heat.
    let sway = vec2<f32>(0.35 * sin(at.y * 0.35 + t * 1.1), 0.0);
    let ship = ship_shape(at + sway, 0.0, length_, 0.0, w * 1.6);
    let cloth = wave_tile(at * vec2<f32>(0.045, 0.06) + s.c.x).w;
    let hull = length_ * 0.075;
    // Her sails in rags, her timbers whole.
    let rags = select(1.0, smoothstep(0.33, 0.5, cloth), at.y > hull);
    let ribs = 0.55 + 0.45 * smoothstep(0.2, 0.8, abs(fract(at.y * 0.55) - 0.5) * 2.0);
    let body = ship.a * rags * select(0.75 + 0.5 * cloth, ribs, at.y < hull);
    // Its light round her, and wisps carried aft.
    let wisp = wave_tile(vec2<f32>(at.x * 0.012 + t * 0.03, at.y * 0.035 - t * 0.006) + s.c.x).w;
    let o = vec2<f32>(at.x + 3.0, at.y - length_ * 0.3) / vec2<f32>(length_ * 0.42, length_ * 0.36);
    let r2 = dot(o, o);
    let halo = exp(-r2 * 1.4) * (0.10 + 0.55 * wisp * wisp) * smoothstep(3.2, 1.6, r2);
    // St Elmo's fire at her mastheads.
    var tips = 0.0;
    for (var m = 0; m < 3; m++) {
        let mast = vec2<f32>((f32(m) - 1.0) * length_ * 0.29, length_ * select(0.69, 0.73, m == 1));
        tips += lamp(at + sway, mast, 0.9 + 0.35 * sin(t * (2.3 + f32(m)) + f32(m) * 2.0));
    }
    var light = vec3<f32>(0.16, 0.95, 0.62) * body * 0.62
        + vec3<f32>(0.10, 0.62, 0.46) * halo * 0.75
        + vec3<f32>(0.6, 1.0, 0.95) * tips * 1.6;
    var alpha = body * 0.55;
    if (below) {
        light *= 0.55;
        alpha *= 0.3;
    }
    return vec4<f32>(light, alpha) * s.b.y;
}

// How high a great iceberg stands at `x`, its middle 0 and its ends +-1, for
// its height; and which way it faces there.
fn berg_top(x: f32, seed: f32) -> f32 {
    let broad = wave_tile(vec2<f32>(x * 0.19, 0.17) + seed).w;
    let fine = wave_tile(vec2<f32>(x * 0.61, 0.61) + seed).w;
    let main = 1.0 - pow(abs(x + 0.30) / 0.62, 1.35);
    let spire = 0.72 - abs(x - 0.52) * 1.9;
    let shelf = 0.26 * smoothstep(1.0, 0.86, abs(x));
    return max(max(main, spire), shelf) * (0.74 + 0.34 * broad) + 0.10 * (fine - 0.5) * step(abs(x), 1.0);
}

// A great iceberg close by (`a`: its waterline amidships, field units a
// metre, haze; `b`: half its length and its height in metres, a seed): lit
// faces and blue ones, bluest in its cracks and through the arch worn in it;
// ice glowing green under the water, and all of it in the sea.
@fragment
fn fs_sight_berg(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    var q = local(in, s.a);
    let w = u.frame.w / s.a.z;
    let below = q.y < 0.0;
    let deep = -q.y;
    if (below) {
        q = mirror(q);
    }
    let seed = s.b.z;
    let x = q.x / s.b.x;
    let y = q.y / s.b.y;
    let top = berg_top(x, seed);
    var dist = (y - top) * s.b.y * 0.6;
    // The arch, through its saddle.
    let hole = (x - 0.17) / 0.115;
    let arch = (0.36 * (1.0 - hole * hole) - y) * s.b.y * 0.5;
    dist = max(dist, arch);
    let alpha = cover(dist, w) * step(abs(x), 1.0);
    // Its faces: planes broken at two sizes, turned to the light or away.
    let side = sign(u.light.x + 1e-4);
    let plane = wave_tile(vec2<f32>(x * 0.42 + y * 0.11, y * 0.30) + seed);
    let chip = wave_tile(vec2<f32>(x * 1.7 - y * 0.4, y * 1.3) + seed * 1.3);
    let slope = top - berg_top(x + 0.02 * side, seed);
    let facing = clamp(0.52 + slope * 7.0 + plane.x * side * 5.0 + plane.y * 2.0 + chip.x * side * 1.6, 0.0, 1.0);
    let lit = u.cloud_lit.rgb;
    let shade = vec3<f32>(0.20, 0.46, 0.68) * lit;
    var colour = mix(shade, lit * vec3<f32>(1.12, 1.12, 1.08), smoothstep(0.25, 0.8, facing));
    // Old ice, blue in bands and cracks, and glowing round the arch.
    let crack = smoothstep(0.10, 0.02, abs(plane.w - 0.5)) * smoothstep(0.35, 0.75, chip.w);
    let band = smoothstep(0.72, 0.82, wave_tile(vec2<f32>(x * 0.10, y * 0.75 + x * 0.25) + seed * 0.7).w);
    let inside = exp(-max(-arch, 0.0) / (s.b.y * 0.06)) * step(y, 0.5) * step(abs(hole), 1.8);
    let blue = clamp(crack * 0.7 + band * 0.55 + inside * 0.85, 0.0, 1.0);
    colour = mix(colour, vec3<f32>(0.06, 0.46, 0.86) * lit, blue);
    // Snow on its tops, a wave-cut notch wet and dark along its foot.
    colour = mix(colour, lit * 1.2, smoothstep(-0.055, -0.01, y - top) * 0.8);
    let foot = smoothstep(0.045, 0.015, y);
    colour = mix(colour, vec3<f32>(0.05, 0.40, 0.52) * lit, foot * 0.8);
    if (!below) {
        return paint(colour, alpha, s.a.w);
    }
    // Under the water: its foot shining up green, over its broken image.
    let green = exp(-deep / (s.b.y * 0.13)) * smoothstep(1.02, 0.8, abs(x));
    let image = alpha * 0.42 * exp(-deep / (s.b.y * 0.8));
    let shown = max(image, green * 0.8);
    let water = mix(mix(colour, u.water.rgb, 0.35), vec3<f32>(0.05, 0.55, 0.55) * lit, green / max(green + image, 1e-3));
    return paint(water, shown, s.a.w);
}

// A harbour town at night along the horizon (`a`: its middle there on the
// level glass, how much of it shows, seconds; `b.x`: a seed): its windows
// and quays, and their lights drawn out in the water.
@fragment
fn fs_sight_town(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let p = level(field_position(in.position.xy, u.frame)) - s.a.xy;
    let x = p.x / 0.46;
    let ends = smoothstep(1.0, 0.55, abs(x));
    // The hill it climbs.
    let hill = (0.030 + 0.035 * wave_tile(vec2<f32>(p.x * 0.35, 0.2) + s.b.x).w) * ends;
    let below = p.y < 0.0;
    var y = p.y;
    var drawn = 1.0;
    if (below) {
        let swell = wave_tile(vec2<f32>(p.x * 2.0, p.y * 9.0) + u.wave_shift.zw);
        drawn = smoothstep(0.35, 0.7, swell.w) * exp(p.y * 16.0);
    }
    let grid = vec2<f32>(p.x * 95.0, select(y * 130.0, 0.5, below));
    let cell = floor(grid);
    let h = hash22(cell + floor(s.b.x));
    let off = (fract(grid) - 0.3 - 0.4 * h) * vec2<f32>(1.0, select(1.0, 0.0, below));
    let there = step(0.42, h.x) * step((cell.y + 0.8) / 130.0, hill);
    let blink = 0.8 + 0.2 * sin(s.a.w * (1.0 + 3.0 * h.y) + h.x * 40.0);
    let light = there * exp(-dot(off, off) * 22.0) * blink * (0.35 + h.y);
    let tint = mix(vec3<f32>(1.0, 0.62, 0.25), vec3<f32>(1.0, 0.92, 0.78), h.x);
    let haze = exp(-abs(p.y) / 0.03) * ends * 0.10;
    let body = cover(p.y - hill, 0.004) * select(1.0, 0.0, below) * 0.7 * s.a.z;
    let shine = tint * light * drawn * ends * 1.7 + vec3<f32>(1.0, 0.6, 0.3) * haze * drawn;
    return vec4<f32>(shine * s.a.z + u.zenith.rgb * 0.25 * body, body);
}

// A shell bursting (`a`: its middle on the level glass, how far it reaches,
// seconds since; `b`: its colour, a seed; `c.x`: 0 a peony, 1 a gold willow
// drooping, 2 its light on the sea, `a.y` the horizon). Only light.
@fragment
fn fs_sight_burst(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let p = level(field_position(in.position.xy, u.frame));
    let age = s.a.w;
    let size = s.a.z;
    let life = exp(-age * 1.15) * smoothstep(3.2, 2.2, age);
    if (s.c.x > 1.5) {
        let near = s.a.y - p.y;
        let x = (p.x - s.a.x) / (size * 0.75);
        let t = wave_tile(vec2<f32>(p.x * 1.5, near * 8.0) + u.wave_shift.zw).w;
        let light = exp(-x * x) * exp(-near * 4.5) * smoothstep(0.34, 0.75, t) * smoothstep(0.0, 0.01, near);
        return vec4<f32>(s.b.rgb * light * life * 1.1, 0.0);
    }
    let willow = s.c.x > 0.5;
    // Flung out fast, slowed by the air, and falling.
    let grown = 1.0 - exp(-age * select(3.0, 2.0, willow));
    var q = (p - s.a.xy) / size;
    let fall = age * age * select(0.035, 0.085, willow);
    var light = vec3<f32>(0.0);
    let colour = select(s.b.rgb, vec3<f32>(1.0, 0.66, 0.25), willow);
    for (var ring = 0; ring < 3; ring++) {
        let n = 26.0 - 7.0 * f32(ring);
        let part = grown * (1.0 - 0.3 * f32(ring));
        // A spoke hangs lower the further out along it, so it curves.
        let r0 = length(q);
        let at = vec2<f32>(q.x, q.y + fall * (r0 / max(part, 0.05)));
        let r = length(at);
        let turn = atan2(at.y, at.x) / TAU * n + 0.37 * f32(ring);
        let k = floor(turn);
        let h = hash22(vec2<f32>(k - n * floor(k / n), s.b.w + f32(ring)));
        let off = (fract(turn) - 0.5 - 0.35 * (h.x - 0.5)) * TAU / n * r;
        let head = part * (0.86 + 0.14 * h.y);
        let wide = 0.013 + 0.006 * grown;
        let line = exp(-off * off / (wide * wide));
        let trail = smoothstep(head * select(0.35, 0.0, willow), head, r) * step(r, head);
        let tip = exp(-(off * off + (r - head) * (r - head)) / (0.022 * 0.022));
        let twinkle = 0.65 + 0.35 * sin(age * 31.0 + h.x * 60.0);
        light += colour * line * trail * 0.55 + mix(colour, vec3<f32>(1.0), 0.55) * tip * twinkle * 1.7;
    }
    let flash = exp(-dot(q, q) * 14.0) * exp(-age * 7.0) * 2.5 + exp(-dot(q, q) * 3.0) * exp(-age * 2.2) * 0.22;
    return vec4<f32>(light * life * 1.7 + mix(colour, vec3<f32>(1.0), 0.4) * flash * smoothstep(1.35, 0.9, length(q)), 0.0);
}

// Paper lanterns (`a`: the horizon's height on the level glass, how much of
// them shows, how long they have been rising, which way the wind takes them;
// `b.x`: a seed): four depths of them, the near ones large and few.
@fragment
fn fs_sight_lanterns(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let p = level(field_position(in.position.xy, u.frame));
    let over = p.y - s.a.x;
    let t = s.a.z;
    var light = vec3<f32>(0.0);
    var alpha = 0.0;
    var q = vec2<f32>(p.x, over);
    var dim = 1.0;
    if (over < 0.0) {
        // In the water: mirrored, broken and drawn out.
        let swell = wave_tile(vec2<f32>(p.x * 1.3, over * 7.0) + u.wave_shift.zw);
        q = vec2<f32>(p.x + swell.x * 0.5, -over * 1.25 + swell.y * 0.35);
        dim = 0.55 * smoothstep(0.3, 0.65, swell.w) * exp(over * 2.6);
    }
    for (var k = 0; k < 4; k++) {
        let f = f32(k);
        let scale = 16.0 / (1.0 + f * 0.95);
        let speed = 0.0042 * (1.0 + f * 0.9);
        let grid = vec2<f32>(q.x - s.a.w * t * speed * 0.55 - s.a.w * q.y * 0.25, q.y - t * speed) * scale;
        let cell = floor(grid);
        let h = hash22(cell + vec2<f32>(f * 17.0 + floor(s.b.x), f * 5.0));
        // Fewer the higher they have to have come, and the nearer they are.
        let many = (0.74 - 0.10 * f) * smoothstep(1.35, 0.25, q.y);
        if (h.x > many) {
            continue;
        }
        let g = hash22(cell * 1.7 + 3.1);
        let sway = 0.05 * sin(s.b.y * 0.8 + g.x * 20.0);
        let size = 0.085 + 0.025 * f * 0.6;
        let o = (fract(grid) - vec2<f32>(0.28 + 0.44 * g.x + sway, 0.28 + 0.44 * g.y)) / size;
        // A paper bag, wider at its shoulders, lit from the flame in its mouth.
        let wide = 0.72 + 0.22 * o.y;
        let dist = max(abs(o.x) - wide, abs(o.y) - 1.0);
        let body = clamp(0.5 - dist * size / scale / u.frame.w, 0.0, 1.0);
        let flame = 0.55 + 0.75 * exp(-(o.y + 1.0) * 1.1);
        let flicker = 0.88 + 0.12 * sin(s.b.y * 7.0 + g.y * 50.0);
        let glow = exp(-dot(o, o) * 0.24) * 0.20;
        let far = 0.5 + 0.17 * f;
        let warm = mix(vec3<f32>(1.0, 0.36, 0.08), vec3<f32>(1.0, 0.68, 0.28), clamp(flame - 0.4, 0.0, 1.0));
        light += (warm * body * flame * 1.5 + vec3<f32>(1.0, 0.42, 0.12) * glow) * flicker * far;
        alpha = max(alpha, body * 0.8);
    }
    let low = smoothstep(0.0, 0.02, abs(over));
    return vec4<f32>(light * dim * low, select(alpha * low, 0.0, over < 0.0)) * s.a.y;
}

// An airship (`a`: her middle, field units a metre, haze; `b`: which way she
// goes, how much her lamps show, her length, seconds): silver, her frames
// showing through her cover, fins at her tail, her cabin and engines under
// her.
@fragment
fn fs_sight_airship(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    var q = local(in, s.a);
    let w = u.frame.w / s.a.z;
    q.x *= s.b.x;
    let length_ = s.b.z;
    let half = length_ * 0.5;
    let x = q.x / half;
    // Blunt at her nose, drawn out to her tail.
    let shape = select(pow(max(1.0 - pow(abs(x), 2.0), 0.0), 0.72), sqrt(max(1.0 - x * x, 0.0)), x > 0.0);
    let radius = length_ * 0.092 * shape;
    var hull = abs(q.y) - radius;
    hull = max(hull, abs(q.x) - half);
    let v = clamp(q.y / max(radius, 0.1), -1.0, 1.0);
    // Round her: which way the light falls on each strake.
    let up = asin(v);
    let sun = clamp(0.35 + 0.65 * sin(up + 0.35) , 0.0, 1.0);
    let frames = smoothstep(0.10, 0.0, abs(fract(q.x / length_ * 22.0) - 0.5) * 2.0 - 0.0) * 0.10;
    let strakes = smoothstep(0.16, 0.0, abs(fract(up * 3.2) - 0.5) * 2.0) * 0.08;
    let sheen = exp(-pow((v - 0.55) / 0.16, 2.0)) * 0.35;
    var colour = mix(u.cloud_shade.rgb * 0.75, u.cloud_lit.rgb * 1.05, sun) * (1.0 - frames - strakes) + u.cloud_lit.rgb * sheen;
    // Fins: one up, one down, one towards us.
    let tail = (q.x + half * 0.98) / length_;
    let fin = max(abs(q.y) - (radius + length_ * 0.062 * smoothstep(0.17, 0.05, tail)), max(-tail, tail - 0.17));
    let flat = max(abs(q.y) - length_ * 0.007, max(-tail, tail - 0.15));
    // Her cabin, well forward, and engines slung along her.
    let cabin = max(abs(q.x - half * 0.52) - length_ * 0.058, abs(q.y + length_ * 0.098) - length_ * 0.014);
    var pods = 1e3;
    for (var k = 0; k < 3; k++) {
        pods = min(pods, length((q - vec2<f32>(half * (0.12 - 0.3 * f32(k)), -length_ * (0.103 - 0.006 * f32(k)))) / vec2<f32>(1.7, 1.0)) - length_ * 0.0085);
    }
    let body = cover(hull, w);
    let extra = max(cover(min(fin, flat), w), cover(min(cabin, pods), w));
    let dark = u.cloud_shade.rgb * 0.45;
    let trim = mix(dark, u.cloud_lit.rgb * 0.55, cover(fin, w) * 0.6);
    colour = mix(trim, colour, body * (1.0 - cover(flat, w) * 0.7));
    let alpha = max(body, extra);
    // Her windows, her running lights, and a glow under her from the cabin.
    let pane = smoothstep(0.35, 0.2, abs(fract(q.x / length_ * 85.0) - 0.5)) * cover(abs(q.y + length_ * 0.097) - length_ * 0.006, w)
        * cover(abs(q.x - half * 0.52) - length_ * 0.052, w);
    let red = lamp(q, vec2<f32>(-half * 0.97, length_ * 0.02), max(w * 1.6, 0.9)) * step(0.5, fract(s.b.w * 0.8));
    let white = lamp(q, vec2<f32>(half * 0.99, 0.0), max(w * 1.6, 0.9));
    let spill = exp(-dot((q - vec2<f32>(half * 0.52, -length_ * 0.09)) / length_ * 14.0, (q - vec2<f32>(half * 0.52, -length_ * 0.09)) / length_ * 14.0)) * 0.35;
    let lit = 0.25 + 0.75 * s.b.y;
    let light = vec3<f32>(1.0, 0.74, 0.38) * (pane * 1.8 + spill) * lit
        + (vec3<f32>(1.0, 0.1, 0.05) * red + vec3<f32>(1.0, 0.95, 0.85) * white) * s.b.y * 2.0;
    return vec4<f32>(mix(colour, u.horizon.rgb, s.a.w) * alpha + light, alpha);
}

// A rocket going up (`a`: where from on the level glass, how far up it is,
// how far it leans; `b`: seconds, how much of it is left, a seed): its flame,
// the trail behind it widening and torn by the winds, and high up its
// exhaust spreading out round it, blue-white. It lights the sea.
@fragment
fn fs_sight_rocket(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let p = level(field_position(in.position.xy, u.frame));
    var y = p.y - s.a.y;
    let up = s.a.z;
    let seed = s.b.z;
    let head = vec2<f32>(s.a.x + s.a.w * up * up, up);
    let bright = 1.0 - smoothstep(1.0, 1.35, up) * 0.6;
    if (y < 0.0) {
        let near = -y;
        let swell = wave_tile(vec2<f32>(p.x * 1.5, near * 8.0) + u.wave_shift.zw).w;
        let x = (p.x - s.a.x - 0.35 * (head.x - s.a.x)) / (0.05 + near * 0.5);
        let shine = exp(-x * x) * exp(-near * 4.0) * smoothstep(0.32, 0.72, swell) * smoothstep(0.0, 0.01, near);
        return vec4<f32>(vec3<f32>(1.0, 0.68, 0.36) * shine * 1.3 * bright * s.b.y, 0.0);
    }
    // The trail: older, and so wider, the further below the rocket.
    let old = max(up - y, 0.0);
    let torn = wave_tile(vec2<f32>(p.x * 0.9, y * 1.1) + seed + s.b.x * 0.001);
    let bent = s.a.x + s.a.w * y * y + (torn.w - 0.5) * 0.11 * old;
    let wide = 0.0035 + 0.030 * smoothstep(0.0, 0.7, old) + 0.028 * y * old;
    let off = (p.x - bent) / wide;
    let puff = wave_tile(vec2<f32>(off * 0.10 + 0.2, y * 3.2) + seed).w;
    let trail = exp(-off * off) * step(y, up) * (0.45 + 0.8 * puff) * exp(-old * 1.1);
    let hot = exp(-old * 16.0);
    let smoke = mix(vec3<f32>(0.55, 0.62, 0.78), vec3<f32>(1.0, 0.70, 0.40), exp(-old * 5.0));
    var light = smoke * trail * (0.34 + 1.5 * hot);
    // The flame at its foot.
    let o = p - vec2<f32>(head.x, s.a.y + up);
    let r = length(o);
    light += (vec3<f32>(1.0, 0.86, 0.62) * (exp(-r * r / 0.00006) * 4.0 + exp(-r / 0.02) * 0.9) + vec3<f32>(1.0, 0.6, 0.3) * exp(-r / 0.11) * 0.22) * bright;
    // Its exhaust in thin air: a bell opening behind it, bright at its rim,
    // rings running out through it.
    let high = smoothstep(0.42, 0.85, up);
    if (high > 0.0) {
        let way = normalize(vec2<f32>(2.0 * s.a.w * up, 1.0));
        let back = -dot(o, way);
        let side = abs(o.x * way.y - o.y * way.x);
        let open = 0.55 * high * sqrt(max(back + 0.02 * high, 0.0) * 0.55);
        let d = side / max(open, 1e-3);
        let bell = smoothstep(1.0, 0.86, d) * smoothstep(-0.02, 0.0, back) * exp(-back * 4.2);
        let rim = exp(-pow((d - 0.88) / 0.10, 2.0)) * smoothstep(-0.02, 0.01, back) * exp(-back * 4.8);
        let rings = 0.75 + 0.25 * sin(back * 90.0 - s.b.x * 5.0);
        light += (vec3<f32>(0.30, 0.52, 1.0) * bell * 0.34 * rings + vec3<f32>(0.70, 0.86, 1.0) * rim * 0.42) * high;
    }
    return vec4<f32>(light * s.b.y, trail * 0.35 * s.b.y * (1.0 - hot));
}

// A lighthouse on its rock (`a`: the rock's middle at the waterline, field
// units a metre, haze; `b`: how far round its lamp has turned, how much
// shows, seconds, a seed): a white tower banded red, two beams sweeping
// round, near the eye flaring over the glass; the seas bursting on the rock.
@fragment
fn fs_sight_lighthouse(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let q0 = local(in, s.a);
    let w = u.frame.w / s.a.z;
    let t = s.b.z;
    let below = q0.y < 0.0;
    var q = q0;
    if (below) {
        q = mirror(q0);
    }
    let lamp_at = vec2<f32>(-4.0, 46.5);
    // The rock, ragged and wet.
    let crag = wave_tile(vec2<f32>(q.x * 0.013, 0.3) + s.b.w);
    let face = wave_tile(q * vec2<f32>(0.02, 0.03) + s.b.w);
    let top = (15.0 - abs(q.x + 3.0) * 0.36) * (0.72 + 0.55 * crag.w) + 2.0 * (face.w - 0.5);
    let rock = q.y - max(top, -1.0);
    // The tower, tapering, its gallery and lantern.
    let ty = q.y - 10.0;
    let tx = q.x - lamp_at.x;
    let half = 4.3 - 0.052 * ty;
    let shaft = max(abs(tx) - half, max(-ty, ty - 33.0));
    let gallery = max(abs(tx) - 3.9, abs(ty - 33.4) - 0.55);
    let lantern = max(abs(tx) - 2.1, abs(ty - 36.5) - 2.9);
    let roof = max(abs(tx) - (41.8 - ty) * 1.05, max(39.2 - ty, ty - 41.8));
    let round_ = clamp(0.5 + 0.5 * tx / half * sign(u.light.x + 1e-4), 0.0, 1.0);
    let band = step(0.5, fract(ty / 13.2 + 0.25));
    let paint_ = mix(vec3<f32>(0.95, 0.94, 0.9), vec3<f32>(0.75, 0.10, 0.07), band);
    // By night the storm's own light is little: some of the lamp's comes
    // back off the rain onto the tower.
    let around = mix(u.cloud_shade.rgb, u.cloud_lit.rgb, round_) + vec3<f32>(0.030, 0.027, 0.021);
    var colour = u.cloud_shade.rgb * (0.16 + 0.35 * face.w) + vec3<f32>(0.006, 0.007, 0.009);
    let tower = cover(shaft, w);
    colour = mix(colour, paint_ * around, tower);
    let iron = cover(min(gallery, roof), w);
    colour = mix(colour, around * 0.18, iron);
    let glass = cover(lantern, w) * (1.0 - iron);
    var alpha = max(max(cover(rock, w), tower), max(iron, glass));
    let window = cover(max(abs(tx + 0.4) - 0.45, abs(fract(ty / 9.0) * 9.0 - 4.5) - 0.8), w) * tower;
    var light = vec3<f32>(1.0, 0.7, 0.3) * window * 0.9;
    // The lamp, and its beams: long when it points across, short and wide
    // as it comes round to the eye, when it blinds.
    let o = q - lamp_at;
    let across = sin(s.b.x);
    let ahead = cos(s.b.x);
    let blind = pow(abs(ahead), 40.0);
    let r = length(o);
    light += vec3<f32>(1.0, 0.92, 0.72) * (glass * 2.0 + exp(-r / 3.0) * 1.3 + exp(-r / 13.0) * (0.22 + 1.7 * blind) + exp(-r / 60.0) * 0.5 * blind);
    let run = abs(o.x) / max(abs(across), 0.02);
    // Raindrops drifting through the beams.
    let rain = 0.6 + 0.65 * wave_tile(vec2<f32>(o.x * 0.012 + t * 0.05, o.y * 0.03 + t * 0.23)).w;
    let spread = 1.1 + run * 0.045;
    let tilt = o.y + o.x * sign(across) * 0.0;
    let beam = exp(-pow(tilt / spread, 2.0)) * exp(-run / 210.0) * rain * smoothstep(0.03, 0.3, abs(across));
    light += vec3<f32>(1.0, 0.93, 0.76) * beam * 0.62 * (1.0 - 0.75 * alpha);
    // Seas bursting up the rock, one after another.
    var spray = 0.0;
    for (var k = 0; k < 2; k++) {
        let f = f32(k);
        let beat = t / (5.3 + 1.9 * f) + 0.5 * f;
        let since = fract(beat) * (5.3 + 1.9 * f);
        let h = hash21(vec2<f32>(floor(beat), 3.0 + f));
        let at = vec2<f32>(mix(-30.0, 24.0, h), 1.0);
        let rise = (17.0 + 15.0 * h) * (1.0 - exp(-since * 2.4)) - 2.2 * since * since;
        let c = (q - at) / vec2<f32>(5.0 + since * 5.0, max(rise, 1.0));
        let drops = wave_tile(q * vec2<f32>(0.035, 0.022) - vec2<f32>(0.0, since * 0.07) + h).w;
        spray += smoothstep(1.05, 0.15, length(c)) * smoothstep(0.30, 0.68, drops) * exp(-since * 0.75) * 1.5;
    }
    let wash = smoothstep(5.0, 0.0, q.y) * smoothstep(48.0, 30.0, abs(q.x + 3.0)) * smoothstep(0.3, 0.6, wave_tile(vec2<f32>(q.x * 0.03 + t * 0.01, q.y * 0.05)).w);
    spray = clamp(spray + wash * 0.8, 0.0, 1.0);
    let foam = mix(u.horizon.rgb, u.cloud_lit.rgb, 0.6) * 1.1 + vec3<f32>(0.05, 0.048, 0.04) * (1.0 + 3.0 * blind);
    colour = mix(colour, foam, spray);
    alpha = max(alpha, spray);
    colour = mix(colour, u.horizon.rgb, 0.12 + s.a.w);
    if (below) {
        let shine = exp(q0.y * 0.05);
        return vec4<f32>(colour * alpha * 0.3 + light * 0.45 * shine, alpha * 0.3) * s.b.y;
    }
    return vec4<f32>(colour * alpha + light, alpha) * s.b.y;
}

// An arm of the kraken (`a`: where it comes out of the sea, field units a
// metre, haze; `b`: how tall it stands in metres, how far it is up, seconds,
// a seed; `c.x`: which way it curls): thick at the water, tapering, its tip
// curling over, suckers pale along its inside; the sea boiling at its foot.
@fragment
fn fs_sight_arm(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let q = local(in, s.a);
    let w = u.frame.w / s.a.z;
    let tall = s.b.x;
    let t = s.b.z;
    let curl = s.c.x;
    // Its spine, followed up from below the water in short lengths, each
    // turned a little more than the last; it rises out as it comes.
    var at = vec2<f32>(0.0, -tall * 1.15 * (1.0 - s.b.y) - 1.0);
    var turn = 0.10 * sin(t * 0.7 + s.b.w) - 0.12 * curl;
    var near = 1e3;
    var along = 0.0;
    var side = 0.0;
    let step_ = tall * 1.45 / 14.0;
    for (var k = 0; k < 14; k++) {
        let f = f32(k) / 14.0;
        let wave = 0.20 * sin(t * 1.15 - f * 5.0 + s.b.w * 3.0);
        turn += curl * (0.02 + 0.62 * f * f * f * 1.5) + wave * (0.25 + f) * 0.62;
        let to = at + vec2<f32>(sin(turn), cos(turn)) * step_;
        let d = to - at;
        let h = clamp(dot(q - at, d) / dot(d, d), 0.0, 1.0);
        let off = q - at - d * h;
        let u_ = (f32(k) + h) / 14.0;
        let thick = tall * 0.072 * pow(1.0 - u_, 0.8) + tall * 0.006;
        let dist = length(off) - thick;
        if (dist < near) {
            near = dist;
            along = u_;
            // -1 along its outside to 1 along the inside of its curl.
            side = (off.x * d.y - off.y * d.x) / (step_ * thick) * curl;
        }
        at = to;
    }
    let shown = cover(near, w) * smoothstep(-w, w, q.y);
    let round_ = sqrt(max(1.0 - side * side, 0.0));
    let mottle = wave_tile(vec2<f32>(along * 2.6, side * 0.12) + s.b.w).w;
    let skin = mix(vec3<f32>(0.20, 0.055, 0.07), vec3<f32>(0.42, 0.14, 0.12), mottle);
    let day = u.cloud_lit.rgb + vec3<f32>(0.012, 0.014, 0.018);
    var colour = skin * day * (0.25 + 0.75 * round_);
    // Wet: a sheen along its outside.
    colour += day * 0.55 * exp(-pow((side + 0.45) / 0.14, 2.0)) * (0.35 + 0.65 * mottle);
    // Its suckers, smaller towards the tip.
    let cups = fract(along * 34.0) - 0.5;
    let cup = length(vec2<f32>(cups * 1.0, (side - 0.68) / 0.62));
    let pale = smoothstep(0.42, 0.32, cup) * smoothstep(0.10, 0.2, cup) * step(0.1, side) * smoothstep(1.0, 0.9, along);
    colour = mix(colour, vec3<f32>(0.85, 0.62, 0.55) * day, pale * 0.85);
    // White water round its foot, and drops falling from it.
    let foot = length(q / vec2<f32>(tall * 0.26, tall * 0.075));
    let churn = wave_tile(q / tall * vec2<f32>(0.7, 1.3) + vec2<f32>(s.b.w, -t * 0.05)).w;
    let boil = smoothstep(1.0, 0.25, foot) * smoothstep(0.25, 0.6, churn) * smoothstep(0.0, 0.25, s.b.y);
    let foam = mix(u.horizon.rgb, u.cloud_lit.rgb, 0.6) * 1.1;
    colour = mix(colour, foam, boil);
    return paint(colour, max(shown, boil), s.a.w * 0.7);
}

// A fireball (`a`: where it comes in and where it ends on the level glass;
// `b`: seconds, how long it burns, a seed, the horizon's height there): a
// blue-green head throwing off sparks, a trail that lingers and drifts, its
// flares lighting the sky and laying a path on the sea. Only light.
@fragment
fn fs_sight_fireball(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let p = level(field_position(in.position.xy, u.frame));
    let t = s.b.x;
    let g = min(t / s.b.y, 1.0);
    let path = s.a.zw - s.a.xy;
    let head = s.a.xy + path * g;
    let long = length(path);
    let way = path / long;
    // Brightening, flaring twice, and out.
    let burning = smoothstep(0.0, 0.25, g) * smoothstep(1.0, 0.94, g);
    let flare = burning * (0.75 + 1.6 * exp(-pow((g - 0.62) / 0.05, 2.0)) + 2.4 * exp(-pow((g - 0.87) / 0.05, 2.0)));
    let o = p - head;
    let r = length(o);
    let sea = p.y < s.b.w;
    if (sea) {
        let near = s.b.w - p.y;
        let swell = wave_tile(vec2<f32>(p.x * 1.4, near * 8.0) + u.wave_shift.zw).w;
        let x = (p.x - head.x) / (0.06 + near * 0.45);
        let shine = (exp(-x * x) * exp(-near * 2.6) * 1.6 + 0.10) * smoothstep(0.32, 0.75, swell);
        return vec4<f32>(vec3<f32>(0.55, 0.95, 0.9) * shine * flare * 0.8, 0.0);
    }
    let across = o.x * way.y - o.y * way.x;
    let behind = -dot(o, way);
    var light = vec3<f32>(0.75, 1.0, 0.95) * (exp(-r * r / 0.00022) * 4.5 + exp(-r / 0.03) * 1.2 + exp(-r / 0.22) * 0.32) * flare;
    // Its trail where it has been: green, then orange, then a dim train the
    // high winds bend.
    let been = dot(p - s.a.xy, way) / long;
    if (been > 0.0 && been < g) {
        let since = t - been * s.b.y;
        let drift = (wave_tile(vec2<f32>(been * 0.8, 0.3) + s.b.z).w - 0.5) * 0.035 * max(since - 1.0, 0.0);
        let wide = 0.0055 + 0.0045 * since;
        let d = (across + drift) / wide;
        let knots = 0.45 + 0.9 * wave_tile(vec2<f32>(been * 3.0, 0.8) + s.b.z).w;
        let cool = exp(-since * 0.85);
        let ember = mix(vec3<f32>(0.55, 0.35, 0.28), vec3<f32>(0.55, 1.0, 0.75), exp(-since * 2.2));
        light += ember * exp(-d * d) * knots * (cool * 1.8 + exp(-since * 0.42) * 0.22) * smoothstep(0.0, 0.12, been);
    }
    // Pieces breaking off it, falling behind and below.
    for (var k = 0; k < 6; k++) {
        let h = hash22(vec2<f32>(f32(k) + 0.5, s.b.z));
        let from_ = 0.55 + 0.07 * f32(k);
        let since = (g - from_) * s.b.y;
        if (since <= 0.0) {
            continue;
        }
        let gone = path * (since / s.b.y) * (0.72 - 0.35 * h.x) + vec2<f32>(0.0, -0.035 * since * since) + vec2<f32>(-way.y, way.x) * (h.y - 0.5) * 0.07 * since;
        let bit = p - (s.a.xy + path * from_ + gone);
        light += vec3<f32>(1.0, 0.62, 0.3) * exp(-dot(bit, bit) / 0.00004) * exp(-since * 1.1) * 3.0;
    }
    return vec4<f32>(light, 0.0);
}
