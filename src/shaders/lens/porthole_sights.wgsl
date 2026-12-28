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

// Point `p` of the glass on the level: turned back by the roll, as `ray`
// turns it.
fn level(p: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(u.view.x * p.x + u.view.y * p.y, u.view.x * p.y - u.view.y * p.x);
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
    let reach = u.optics.y / max(-d.y, 1e-4);
    let t = wave_tile(d.xz * reach / u.waves.w + u.wave_shift.zw);
    let tilt = t.xy * u.waves.y * 2.0;
    let shape = landmark(s.a, s.b.x, az + tilt.x, -d.y + tilt.y);
    let alpha = shape.a * 0.5;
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
// falling; `c`: how flat the sea looks from here, and a seed).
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
    alpha += smoothstep(1.0, 0.6, churn) * exp(-age * 1.5);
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
            let plume = exp(-fall * fall) * exp(-back / (length_ * 1.5)) * smoothstep(-2.0, 2.0, back);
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
    let along = head - tail;
    let t = clamp(dot(p - tail, along) / max(dot(along, along), 1e-8), 0.0, 1.0);
    let off = length(p - (tail + along * t)) / s.b.x;
    let light = exp(-off * off) * t * t * s.b.y * (1.0 - s.b.z);
    let r = length(p - head) / (s.b.x * 1.3);
    return vec4<f32>(s.c.rgb * (light + exp(-r * r) * s.b.y * (1.0 - s.b.z)), 0.0);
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
    let middle = (base + top) * 0.5;
    let spread = length(top - base);
    let r = length(p - middle) / (spread * 0.8);
    let glow = exp(-r * r) * s.b.y;
    var near = 1e3;
    var last = top;
    for (var k = 1; k <= 7; k++) {
        let f = f32(k) / 7.0;
        let jitter = (hash21(vec2<f32>(f32(k), s.b.x)) - 0.5) * spread * 0.35 * (1.0 - abs(f - 0.5));
        let to = mix(top, base, f) + vec2<f32>(select(jitter, 0.0, k == 7), 0.0);
        let along = to - last;
        let t = clamp(dot(p - last, along) / max(dot(along, along), 1e-8), 0.0, 1.0);
        near = min(near, length(p - last - along * t));
        last = to;
    }
    let n = near / s.b.w;
    let bolt = exp(-n * n) * s.b.z;
    return vec4<f32>(vec3<f32>(0.75, 0.8, 1.0) * (bolt * 2.0 + glow * 0.5), 0.0);
}
