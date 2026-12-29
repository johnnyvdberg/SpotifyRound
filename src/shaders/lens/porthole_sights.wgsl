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
