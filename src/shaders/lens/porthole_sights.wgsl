// The sight layer: what passes the porthole, drawn before the view each
// frame (`Lens::render_shot`) and read through the glass (`sighted`).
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

// How many pixels of the glass one of this layer is, each way: 2 for the kinds
// that are all soft (`sights::SOFT`), which have a smaller layer of their own.
override SOFT: f32 = 1.0;

// Where on the glass the pixel at `at` of this layer is: it holds only the rows
// of it that the shapes are in (`sights::rows`), a soft kind's all of them.
fn spot(at: vec2<f32>) -> vec2<f32> {
    return field_position(at * SOFT + vec2<f32>(0.0, select(u.layer.x, 0.0, SOFT > 1.0)), u.frame);
}

// The quad of shape `i`: two triangles over its area.
@vertex
fn vs_sight(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> SightVarying {
    let r = u.shapes[i].area;
    let corner = mix(r.xy, r.zw, quad_corner(v));
    var out: SightVarying;
    out.position = vec4<f32>(corner * u.frame.z / u.frame.x, 0.0, 1.0);
    out.index = i;
    return out;
}

// Point `q` of the level glass where it is on the glass: `level` undone.
fn unlevel(q: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(u.view.x * q.x - u.view.y * q.y, u.view.y * q.x + u.view.x * q.y);
}

// Fades what a shape lays on the sea out before its quad's lower edge.
fn runs_out(p: vec2<f32>, shape: Shape) -> f32 {
    return smoothstep(0.0, 0.16, p.y - shape.area.y);
}

// What the soft kinds have drawn, laid in this layer.
@fragment
fn fs_sight_soft(in: SightVarying) -> @location(0) vec4<f32> {
    // (Up to the horizon, when the rest is laid over the sky.)
    let laid = step(ray(spot(in.position.xy)).y, u.shapes[in.index].a.x);
    return laid * textureSampleLevel(sights, baked_sampler, (in.position.xy + vec2<f32>(0.0, u.layer.x)) / (2.0 * u.frame.xy), 0.0);
}

// A shape of many quads (`Kind::quads`) numbers them from `MANY` times its
// own number.
const MANY: u32 = 2048u;

struct BitVarying {
    @builtin(position) position: vec4<f32>,
    // The shape, and what the kind makes of the rest.
    @location(0) @interpolate(flat) index: u32,
    @location(1) at: vec2<f32>,
    @location(2) @interpolate(flat) look: vec4<f32>,
};

// The corner of a quad vertex `v` is, each way -1 or 1.
fn corner(v: u32) -> vec2<f32> {
    return quad_corner(v) * 2.0 - 1.0;
}

fn on_glass(q: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(unlevel(q) * u.frame.z / u.frame.x, 0.0, 1.0);
}

// The soft sights over the horizon, laid over the sky, behind all the others: a
// quad over where they are, as the bevel shows it.
@vertex
fn vs_soft(@builtin(vertex_index) v: u32) -> @builtin(position) vec4<f32> {
    let low = min(u.soft.xy, u.soft.xy / 1.05);
    let high = max(u.soft.zw, u.soft.zw / 1.05);
    return round_glass(mix(low, high, quad_corner(v)));
}

@fragment
fn fs_soft(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let p = field_position(position.xy, u.frame);
    let bent = p * (1.0 + 0.05 * smoothstep(BEVEL, 1.0, length(p)));
    let d = ray(bent);
    let at = vec2<f32>(u.frame.x + bent.x * u.frame.z, u.frame.y - bent.y * u.frame.z) / (2.0 * u.frame.xy);
    let soft = textureSampleLevel(softly, baked_sampler, at, 0.0);
    let sky = textureSampleLevel(heavens, baked_sampler, in_heavens(d), 0.0).rgb;
    let shown = step(0.0, d.y) * step(dot(p, p), 1.01) * (1.0 - sight_at(bent).a);
    return laid_over(sky, sky * (1.0 - soft.a) + soft.rgb, shown);
}

// The colour and how much of it to lay over the frame, encoded as it is, for it
// to show `then` where it shows `now`, as far as `shown`.
fn laid_over(now: vec3<f32>, then: vec3<f32>, shown: f32) -> vec4<f32> {
    let there = encode(now).rgb;
    let more = encode(then).rgb - there;
    let most = max(more / max(1.0 - there, vec3<f32>(1e-3)), -more / max(there, vec3<f32>(1e-3)));
    let much = clamp(max(max(most.r, most.g), most.b), 1e-4, 1.0);
    return vec4<f32>(there + more / much, much * shown);
}

struct StarVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) at: vec2<f32>,
    // Its colour, and how fast it falls off.
    @location(1) @interpolate(flat) light: vec4<f32>,
    // Where the heavens hold the clouds over it.
    @location(2) @interpolate(flat) behind: vec2<f32>,
    // The point of the glass, as the bevel bends it.
    @location(3) @interpolate(linear) bent: vec2<f32>,
};

// The `n`th of a row of numbers in 0..1 with nothing to do with each other
// (PCG): `hash21` is not up to neighbours in one row.
fn strewn(n: u32) -> f32 {
    let state = n * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return f32(((word >> 22u) ^ word) >> 8u) / 16777216.0;
}

// The stars, over the sky, a quad each, no larger than it shows: strewn evenly over a
// stereographic map of the sky ahead, from the horizon to above the glass,
// most of them faint. The moon hides those behind it.
@vertex
fn vs_star(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> StarVarying {
    let n = i * 4u;
    let h = vec2<f32>(strewn(n), strewn(n + 1u));
    var g = vec2<f32>(strewn(n + 2u), strewn(n + 3u));
    // The tangent of half its angle from overhead.
    let r = sqrt(mix(0.1975, 1.0, h.x));
    let az = (h.y - 0.5) * 1.2;
    let size = 2.0 / (1.0 + r * r);
    var d = vec3<f32>(vec2<f32>(sin(az), cos(az)) * r * size, size - 1.0).xzy;
    // The first is the evening star, and the morning's: out before the others,
    // over where the sun is.
    let venus = n == 0u && u.dusk.x > 0.0;
    if (venus) {
        let over = vec2<f32>(atan2(u.sun.x, u.sun.z) * 0.45, u.sun.y + 0.40);
        d = vec3<f32>(sin(over.x) * sqrt(1.0 - over.y * over.y), over.y, cos(over.x) * sqrt(1.0 - over.y * over.y));
        g = vec2<f32>(1.0, 1.0);
    }
    // On the level glass: `way` undone.
    let ahead = d.y * u.view.w + d.z * u.view.z;
    let q = vec2<f32>(d.x, d.y * u.view.z - d.z * u.view.w) / (ahead * u.optics.x);
    let m = (unlevel(q) - u.moon.xy) * u.moon.z;
    // From faint to a rare brilliant one, blue-white to amber.
    let bright = g.x;
    let much = g.y * g.y * g.y;
    var amount = bright * bright * (0.25 * g.y + 1.6 * much * g.y) * smoothstep(0.0, 0.1, d.y) * u.zenith.w;
    if (venus) {
        amount = 4.0 * min(u.zenith.w * 5.0, 1.0) * u.dusk.x;
    }
    var out: StarVarying;
    out.position = vec4<f32>(0.0);
    if (amount < 0.004 || dot(q, q) > 1.08 || dot(m, m) < 1.1) {
        return out;
    }
    let tint = mix(vec3<f32>(1.0, 0.78, 0.55), vec3<f32>(0.72, 0.86, 1.0), fract(g.y * 37.0));
    let fall = 6.0 - 3.0 * much;
    let reach = sqrt(log(amount / 0.002) / fall);
    out.at = corner(v) * reach;
    out.bent = unlevel(q + out.at * size / (270.0 * u.optics.x * ahead));
    // Where the bevel shows that (`part` undone).
    var p = out.bent;
    p = out.bent / (1.0 + 0.05 * smoothstep(BEVEL, 1.0, length(p)));
    p = out.bent / (1.0 + 0.05 * smoothstep(BEVEL, 1.0, length(p)));
    out.position = round_glass(p);
    out.light = vec4<f32>(tint * amount, fall);
    out.behind = in_heavens(d);
    return out;
}

@fragment
fn fs_star(in: StarVarying) -> @location(0) vec4<f32> {
    let sky = textureSampleLevel(heavens, baked_sampler, in.behind, 0.0);
    let light = in.light.rgb * (exp(-dot(in.at, in.at) * in.light.w) * sky.a);
    return laid_over(sky.rgb, sky.rgb + light, 1.0 - sight_at(in.bent).a);
}

// How much of what is beyond the clouds comes through them towards `d`, as of
// the stars; all of it below the horizon, where a light is on the sea.
fn beyond(d: vec3<f32>) -> f32 {
    return select(textureSampleLevel(heavens, baked_sampler, in_heavens(d), 0.0).a, 1.0, d.y < 0.0);
}

// How the sea at field point `p` catches a light over it: where from the
// waves send it (their slope), and how much of the pixel shines, from the
// same waves as `sea`, evening out as they grow too fine to see.
fn shine(p: vec2<f32>) -> vec3<f32> {
    let d = ray(p);
    let reach = u.optics.y / max(-d.y, 1e-3);
    let at = d.xz * reach;
    let big = far_waves(at * u.waves.z + u.wave_shift.xy, u.waves.z, reach);
    let small = far_waves(rotate(at, 0.9) * u.waves.w + u.wave_shift.zw, u.waves.w, reach);
    let clear = exp(-reach * reach * 0.00006);
    let slope = big.xy * u.waves.x + rotate(small.xy, -0.9) * u.waves.y;
    let lit = smoothstep(0.22, 0.62, small.w * 0.65 + big.w * 0.35);
    return vec3<f32>(slope * clear, mix(0.42, lit, clear));
}

// It for lights spread over much of the sea: from the chop alone.
fn glimmer(p: vec2<f32>) -> vec3<f32> {
    let d = way(p);
    let reach = u.optics.y / max(-d.y, 1e-3);
    let small = far_waves(rotate(d.xz * reach, 0.9) * u.waves.w + u.wave_shift.zw, u.waves.w, reach);
    let clear = exp(-reach * reach * 0.00006);
    let lit = smoothstep(0.2, 0.62, small.w * 0.88 + 0.06);
    return vec3<f32>(rotate(small.xy, -0.9) * (u.waves.y * clear * 1.4), mix(0.42, lit, clear));
}

// The pixel in a shape's own metres, from its anchor `a`.
fn local(in: SightVarying, a: vec4<f32>) -> vec2<f32> {
    let p = spot(in.position.xy);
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
    if (s.w >= 2.0) {
        // A ship hull down: a low hull and a block amidships; her lamps
        // at night.
        let hull = select(0.35, 1.0, abs(x - 0.1) < 0.28);
        let h = s.z * hull * smoothstep(1.0, 0.9, abs(x));
        let lamp = min(abs(x - 0.1), abs(x + 0.7)) * s.y;
        let lamp_h = e - s.z * select(0.4, 1.15, abs(x - 0.1) < 0.1);
        let lamps = exp(-(lamp * lamp + lamp_h * lamp_h) / (pixel * pixel * 2.0)) * u.scene_look.z;
        let shown = smoothstep(h + pixel, h - pixel, e);
        return vec4<f32>(u.cloud_shade.rgb * 0.25 * shown + vec3<f32>(1.0, 0.85, 0.6) * lamps * 3.0, max(shown, min(lamps, 1.0)));
    }
    // An island: hills, the higher in the middle; or an iceberg, tabular to
    // peaked. First how high it stands here, rough along its top: the wave
    // tile's height, read along a line.
    let ice = s.w >= 0.5;
    var rough = 0.5;
    let lean = 0.4 * sin(i * 2.7 + 1.0);
    var h = 0.0;
    var slope = 0.0;
    if (ice) {
        rough = wave_tile(vec2<f32>(az * 9.0, i * 0.37)).w;
        h = s.z * smoothstep(1.0, 0.75, abs(x)) * mix(1.0, 1.0 - abs(x), s.w - 1.0) * (0.86 + 0.14 * rough) * (1.0 + 0.3 * lean * x);
    } else {
        let big = wave_tile(vec2<f32>(az * 2.2, 0.71));
        let small = wave_tile(vec2<f32>(az * 4.7, 0.23));
        let hills = 0.25 + 0.75 * smoothstep(0.25, 0.7, 0.75 * big.w + 0.25 * small.w);
        let across = 1.0 - x * x;
        h = s.z * across * (1.6 - 0.6 * across) * hills * (0.9 + 0.1 * small.w);
        slope = 0.75 * big.x + 0.5 * small.x;
    }
    let shown = smoothstep(h + pixel, h - pixel, e);
    if (shown <= 0.0) {
        return vec4<f32>(0.0);
    }
    // Which way the light falls across it (+1 from the right), and how
    // high up it the pixel is.
    let side = sign(u.light.x - s.x);
    let up = clamp(e / max(s.z, 1e-4), 0.0, 1.0);
    // Its face: blocks of rock or ice, and those again, from their tile.
    let p = vec2<f32>(az, e) / pixel;
    let large = facet(p * vec2<f32>(0.062, 0.050) + i * 3.7);
    let small = rock_tile((p * vec2<f32>(0.21, 0.15) + i * 5.3) / FACETS);
    let grain = small.a - 0.5;
    let turned = 0.6 * large.xy + 0.4 * (small.xy - 0.5);
    let crag = -turned.x * side - 0.4 * turned.y - 0.35 * grain;
    var colour: vec3<f32>;
    if (ice) {
        // White on the side the light falls on, broken by its facets, blue
        // in its shade and at the waterline. The edge between the two runs
        // down it slantwise, notched.
        let edge = x - lean + 0.5 * (up - 0.5) * sign(lean) + 0.5 * large.x + 0.3 * (rough - 0.5);
        let lit = clamp(mix(0.42, 0.92, smoothstep(-0.28, 0.28, edge * side)) - 0.42 * crag, 0.0, 1.0);
        colour = mix(vec3<f32>(0.3, 0.48, 0.6) * u.cloud_lit.rgb, u.cloud_lit.rgb * 1.1, lit * (0.75 + 0.25 * up));
    } else {
        // Wooded and dark against the sky; the slopes turned to the light
        // lit, the others in shade; hazier down by the water.
        let facing = clamp(0.5 - 3.0 * slope * side * up - 0.9 * crag, 0.0, 1.0) * u.light.w;
        colour = (0.8 + 0.4 * smoothstep(0.0, 0.25, large.z) + 0.3 * grain) * mix(u.cloud_shade.rgb * 0.3, u.cloud_lit.rgb * 0.55, facing * 0.6);
        colour = mix(colour, u.horizon.rgb, 0.3 + 0.25 * (1.0 - up));
    }
    return vec4<f32>(colour * shown, shown);
}

// The landmarks on the horizon, and their reflections broken by the waves:
// `a` the landmark, `b.x` its number.
@fragment
fn fs_sight_scenery(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let d = ray(spot(in.position.xy));
    let az = atan2(d.x, d.z);
    // Below the horizon its image, broken into bands by the swell: read in
    // angle, wide across and fine down, as far-off water is too fine to read
    // in metres.
    let below = d.y < 0.0;
    // Nothing stands so high over it, the swell in its image and all.
    if (abs(d.y) > s.a.z * 1.35 + 4.0 * u.frame.w * u.optics.x + select(0.0, 0.8 * u.waves.y, below)) {
        return vec4<f32>(0.0);
    }
    var t = vec4<f32>(0.0);
    if (below) {
        t = wave_tile(vec2<f32>(az * 6.0, d.y * 120.0) + u.wave_shift.zw);
    }
    let tilt = select(vec2<f32>(0.0), t.xy * u.waves.y * vec2<f32>(0.4, 0.8), below);
    let shape = landmark(s.a, s.b.x, az + tilt.x, abs(d.y) + tilt.y);
    if (below) {
        let alpha = shape.a * (0.2 + 0.25 * t.w);
        return vec4<f32>(mix(shape.rgb * 0.5, u.water.rgb * alpha, 0.5), alpha);
    }
    return vec4<f32>(mix(shape.rgb, u.horizon.rgb * shape.a, 0.35), shape.a);
}

// Broken rock, once, over a tile: which way each face of it is turned, to the
// right and up (0..1 each), and how far it is from the crack round it; and in
// `a`, smooth noise.
@fragment
fn fs_bake_rock(in: Varying) -> @location(0) vec4<f32> {
    let q = fract((in.position.xy - ROCK_AT - 1.0) / (TILE - 2.0));
    let p = q * FACETS;
    let cell = floor(p);
    let at = p - cell;
    var near = 9.0;
    var next = 9.0;
    var turned = vec2<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let c = vec2<f32>(f32(x), f32(y));
            let h = hash22((cell + c + FACETS) % FACETS + 0.37);
            let to_ = c + 0.1 + 0.8 * h - at;
            let far = dot(to_, to_);
            if (far < near) {
                next = near;
                near = far;
                turned = fract(h * 7.31);
            } else {
                next = min(next, far);
            }
        }
    }
    return vec4<f32>(turned, sqrt(next) - sqrt(near), tile_noise(q, GRAINS));
}

fn rock_tile(at: vec2<f32>) -> vec4<f32> {
    let uv = (fract(at) * (TILE - 2.0) + 1.0 + ROCK_AT) / BAKE_SIZE;
    return textureSampleLevel(baked, baked_sampler, uv, 0.0);
}

// The face of it at `p`, a face about 1 wide: its turn (-0.5 to 0.5 each),
// and how far from the crack.
fn facet(p: vec2<f32>) -> vec3<f32> {
    return rock_tile(p / FACETS).xyz - vec3<f32>(0.5, 0.5, 0.0);
}

// `noise`, from the tile: for what is fine, as it is a little angular.
fn grit(p: vec2<f32>) -> f32 {
    return rock_tile(p / GRAINS).a;
}

// Rock at `p` (in its own large features), a pixel `w` wide there, lit from
// `side`: how much light falls on it, how open it is (0 deep in a crack), and
// how level (ledges). Buttresses, split into blocks, and those again.
fn rock(p: vec2<f32>, w: f32, side: f32, front: f32) -> vec3<f32> {
    let q = p * vec2<f32>(1.15, 0.52) + 0.34 * vec2<f32>(grit(p * 1.9 + 3.1), grit(p * 1.9 + 11.7));
    let large = facet(q * 1.5);
    let small = facet(vec2<f32>(0.94 * q.x + 0.34 * q.y, 0.94 * q.y - 0.34 * q.x) * 3.7 + 5.0);
    let fine = facet(vec2<f32>(0.9 * q.x - 0.43 * q.y, 0.9 * q.y + 0.43 * q.x) * 8.3 + 9.0);
    // The finest only as far as there are pixels for it.
    let seen_ = smoothstep(0.16, 0.05, w);
    let turned = 0.55 * large.xy + 0.42 * small.xy + 0.26 * seen_ * fine.xy;
    let bulk = grit(p * 0.7 + vec2<f32>(0.3 * side, 0.12)) - grit(p * 0.7);
    let light = 0.33 + 0.42 * front + 0.85 * turned.x * side + 0.36 * turned.y - 1.1 * bulk;
    // Cracked open here and there, not all round every block.
    let split = smoothstep(0.42, 0.68, grit(p * 1.3 + 21.0));
    let open_ = (1.0 - 0.75 * split * smoothstep(0.13, 0.0, large.z)) * (1.0 - 0.3 * split * smoothstep(0.16, 0.0, small.z))
        * mix(0.72, 1.0, smoothstep(0.25, 0.6, grit(p * vec2<f32>(2.2, 0.8) + 33.0)));
    return vec3<f32>(clamp(light, 0.06, 1.15), open_, smoothstep(0.08, 0.36, turned.y));
}

// The grain of a face far off, `p` in pixels, about nought: chutes, ledges
// and rubble too small to have a shape, which still keep it from looking
// smooth. `steep`: how much more upright than wide.
fn rubble(p: vec2<f32>, steep: f32, side: f32) -> f32 {
    let q = vec2<f32>(p.x + 7.0 * (grit(p * 0.045) - 0.5), p.y / steep);
    let away = vec2<f32>(0.45 * side, 0.30);
    let coarse = grit(q * 0.21) - grit(q * 0.21 + 0.8 * away);
    let middle = grit(q * 0.43 + 9.0) - grit(q * 0.43 + 9.0 + away);
    let fine = grit(q * 0.90 + 23.0) - 0.5;
    return 1.1 * coarse + 0.9 * middle + 0.55 * fine;
}

// The heights of worn mountains, once: ridges on ridges, the finer the steeper
// they stand, for the coasts that are seen in the round (`terrain`). Its
// height, 0 to 1, how steep it is along and out, and how open (0.5 on a
// slope, less in a gully, more on a ridge).
@fragment
fn fs_bake_land(in: Varying) -> @location(0) vec4<f32> {
    let q = (in.position.xy - LAND_AT - 1.0) / (LAND - 2.0);
    let e = 1.0 / (LAND - 2.0);
    let h = land_height(q);
    let dx = land_height(q + vec2<f32>(e, 0.0)) - land_height(q - vec2<f32>(e, 0.0));
    let dz = land_height(q + vec2<f32>(0.0, e)) - land_height(q - vec2<f32>(0.0, e));
    let w = 7.0 * e;
    let about = 0.25 * (land_height(q + vec2<f32>(w, 0.0)) + land_height(q - vec2<f32>(w, 0.0))
        + land_height(q + vec2<f32>(0.0, w)) + land_height(q - vec2<f32>(0.0, w)));
    return vec4<f32>(h, dx / (2.0 * e), dz / (2.0 * e), clamp(0.5 + 6.0 * (h - about), 0.0, 1.0));
}

fn land_height(q: vec2<f32>) -> f32 {
    // Bent, so no ridge runs straight.
    let p = q + 0.11 * (vec2<f32>(tile_noise(q + 0.13, 4.0), tile_noise(q + 0.57, 4.0)) - 0.5)
        + 0.03 * (vec2<f32>(tile_noise(q + 0.29, 13.0), tile_noise(q + 0.83, 13.0)) - 0.5);
    var h = 0.0;
    var size = 0.5;
    var cells = 3.0;
    var on = 1.0;
    for (var k = 0; k < 7; k++) {
        let n = 1.0 - abs(2.0 * tile_noise(p + 0.173 * f32(k), cells) - 1.0);
        let ridge = n * n;
        h += size * ridge * on;
        // The small ridges are on the large ones, and the valleys smooth.
        on = clamp(ridge * 1.7, 0.0, 1.0);
        size *= 0.5;
        cells *= 2.0;
    }
    return h;
}

fn land_tile(at: vec2<f32>) -> vec4<f32> {
    let uv = (fract(at) * (LAND - 2.0) + 1.0 + LAND_AT) / BAKE_SIZE;
    return textureSampleLevel(baked, baked_sampler, uv, 0.0);
}

// Where the peaks' heights are read: aslant, or their tile would show twice
// along a coast.
fn ranges(o: f32, z: f32, n: f32) -> vec2<f32> {
    return vec2<f32>(o * 1.15 + z * 0.22 + 7.0 * n, z * 0.60 - o * 0.43 + 3.0 * n);
}

// How high the land stands, of its height, at `o` radians along the coast and
// `z` of the way in from the shore: `kind`, `sights::Coast`.
fn land(s: Shape, kind: i32, o: f32, z: f32) -> f32 {
    let n = s.b.x;
    let x = o / s.a.y;
    if (kind == 13) {
        // Peaks: foothills, and the ranges rising behind them, here to
        // summits and there to passes.
        let t = land_tile(ranges(o, z, n)).x;
        let massif = smoothstep(0.15, 0.45, land_tile(vec2<f32>(o * 0.31 + 3.0 * n, z * 0.11 + n)).x);
        let hills = 0.42 * t * smoothstep(0.0, 0.30, z);
        let range = 1.25 * t * (0.50 + 0.95 * t) * (0.66 + 0.34 * massif) * smoothstep(0.18, 0.72, z);
        return (0.02 + max(hills, range)) * smoothstep(1.0, 0.45, abs(x)) * smoothstep(0.0, 0.05, z);
    }
    if (kind == 14) {
        // A volcano long asleep: its cone cut by gullies that run down from
        // the crater's rim.
        let p = vec2<f32>(x, (z - 0.5) * 1.5);
        let r = length(p);
        let t = land_tile(p / max(r, 0.02) * 0.62 + p * 0.45 + 5.0 * n);
        let slope = pow(max(1.0 - r, 0.0), 1.75);
        let cone = min(slope, 0.60 + 2.4 * r);
        return cone * (0.62 + 0.75 * t.x * smoothstep(0.0, 0.3, r)) * smoothstep(1.0, 0.93, r);
    }
    if (kind == 15) {
        // Limestone towers, each out of the water by itself, in four rows: sheer,
        // round on top, no two as high or as broad.
        let row = floor(z * 4.0);
        let along = o * 15.0 + 0.37 * row + 9.0 * n;
        let h = hash22(vec2<f32>(floor(along), row + floor(n * 100.0)));
        let g = hash21(vec2<f32>(row + 3.7, floor(along)));
        let half = 0.24 + 0.24 * h.y;
        let rough = land_tile(vec2<f32>(o * 4.0, z * 3.0) + n).x;
        let p = vec2<f32>((fract(along) - 0.5 - (0.48 - half) * (2.0 * g - 1.0)) / half, (fract(z * 4.0) - 0.5) / 0.46);
        let r = length(p) + 0.55 * (rough - 0.42);
        let there = step(0.36, fract(g * 7.7)) * smoothstep(1.0, 0.8, abs(x));
        return there * (0.30 + 0.70 * h.x) * smoothstep(1.0, 0.70, r) * (1.0 - 0.46 * r * r);
    }
    // Tablelands: the plain, a bench, and what is left of the old level.
    let t = land_tile(vec2<f32>(o * 0.85 + 7.0 * n, z * 0.42 + 2.0 * n));
    let rim = t.x + 0.05 * (t.w - 0.5);
    let high = 0.07 + 0.25 * t.x + 0.30 * smoothstep(0.27, 0.31, rim) + 0.42 * smoothstep(0.42, 0.455, rim);
    return high * smoothstep(1.0, 0.82, abs(x)) * smoothstep(0.0, 0.08, z);
}

// A coast seen in the round, as `coast` has the others: from the shore in, the
// first of the land that stands as high as the pixel looks; lit by the lamp as
// it lies, in the shadow of what stands before that, and paler the further in.
fn terrain(s: Shape, kind: i32, o: f32, e: f32) -> vec4<f32> {
    if (abs(o) >= s.a.y) {
        return vec4<f32>(0.0);
    }
    // How deep the land is, in radians as it is wide; how much lower what is
    // at its back looks.
    const DEEP: f32 = 0.5;
    const BACK: f32 = 0.5;
    const STEPS: i32 = 32;
    let pixel = u.frame.w * u.optics.x;
    let tall = s.a.z;
    let up = e / tall;
    var z = 0.0;
    var before = 0.0;
    var best = -9.0;
    var best_z = 0.0;
    var found = false;
    for (var k = 0; k < STEPS; k++) {
        z = (f32(k) + 0.5) / f32(STEPS);
        let over = land(s, kind, o, z) - up * (1.0 + BACK * z);
        if (over > best) {
            best = over;
            best_z = z;
        }
        if (over > 0.0) {
            found = true;
            break;
        }
        before = z;
    }
    if (found) {
        // To where it is met, between the last two.
        var after = z;
        for (var k = 0; k < 4; k++) {
            z = 0.5 * (before + after);
            if (land(s, kind, o, z) > up * (1.0 + BACK * z)) {
                after = z;
            } else {
                before = z;
            }
        }
        z = after;
    } else {
        z = best_z;
    }
    let shown = select(smoothstep(-1.2 * pixel, 0.0, best * tall), 1.0, found);
    if (shown <= 0.0) {
        return vec4<f32>(0.0);
    }
    let h = land(s, kind, o, z);
    let dx = 1.5 * pixel;
    let dz = 0.006;
    let along = (land(s, kind, o + dx, z) - land(s, kind, o - dx, z)) * tall / (2.0 * dx);
    let inward = (land(s, kind, o, z + dz) - land(s, kind, o, z - dz)) * tall / (2.0 * dz * DEEP);
    // (Mountains further off than they are drawn: their slopes stand out more.)
    let normal = normalize(vec3<f32>(-along, select(0.62, 0.42, kind == 13), -inward));
    let level_ = normal.y;
    // The lamp, and the shadow of what stands towards it.
    let lamp = u.light.xyz;
    var hides = 0.0;
    for (var k = 1; k <= 6; k++) {
        let d = 0.011 * f32(k) * (1.0 + 0.25 * f32(k));
        let there = land(s, kind, o + lamp.x * d, clamp(z + lamp.z * d / DEEP, 0.0, 1.0));
        hides = max(hides, there - h - max(lamp.y, 0.03) * d / tall);
    }
    let direct = max(dot(normal, lamp), 0.0) * (1.0 - smoothstep(0.0, 0.10, hides)) * u.light.w;
    let t = land_tile(ranges(o, z, s.b.x));
    let side = sign(lamp.x - s.a.x);
    let worn = rubble(vec2<f32>(o, e) / pixel, 1.6, side);
    let coarse = grit(vec2<f32>(o * 70.0, h * 9.0 + z * 20.0));
    // What the sky sheds on it: most on what is level and open.
    var open_ = 0.55 + 0.45 * level_;
    var ground: vec3<f32>;
    if (kind == 13) {
        open_ *= 0.55 + 0.9 * t.w;
        let stone = mix(vec3<f32>(0.25, 0.24, 0.25), vec3<f32>(0.40, 0.36, 0.32), coarse) * (1.0 + 0.55 * worn);
        let wood = mix(vec3<f32>(0.05, 0.09, 0.05), vec3<f32>(0.13, 0.17, 0.08), coarse);
        ground = mix(wood, stone, smoothstep(0.16, 0.34, h + 0.12 * (coarse - 0.5) + 0.25 * (0.6 - level_)));
        // Snow where it can lie, and lower down the gullies.
        let line = select(0.36, 0.12, s.b.w > 0.5);
        let lies = smoothstep(line - 0.08, line + 0.12, h + 0.16 * (0.5 - t.w) + 0.1 * (coarse - 0.5))
            * smoothstep(0.20, 0.42, level_ + 0.25 * worn);
        ground = mix(ground, vec3<f32>(1.08, 1.12, 1.18), lies);
    } else if (kind == 14) {
        let forest = mix(vec3<f32>(0.045, 0.10, 0.035), vec3<f32>(0.15, 0.23, 0.07), coarse * 0.6 + 0.5 * level_) * (1.0 + 0.5 * worn);
        let lava = vec3<f32>(0.20, 0.15, 0.13) * (0.8 + 0.5 * coarse + 0.5 * worn);
        ground = mix(forest, lava, max(smoothstep(0.52, 0.78, h + 0.15 * (coarse - 0.5)), smoothstep(0.50, 0.34, level_)));
        ground = mix(vec3<f32>(0.62, 0.55, 0.42), ground, smoothstep(0.012, 0.03, h));
    } else if (kind == 15) {
        // Pale rock stained down its face; jungle on all it can hold to.
        let stain = grit(vec2<f32>(o * 260.0, up * 2.2));
        let stone = mix(vec3<f32>(0.34, 0.32, 0.28), vec3<f32>(0.70, 0.67, 0.59), smoothstep(0.25, 0.7, stain)) * (1.0 + 0.45 * worn);
        let leaves = grit(vec2<f32>(o * 190.0 + 3.0, up * 14.0));
        let jungle = mix(vec3<f32>(0.05, 0.11, 0.04), vec3<f32>(0.16, 0.25, 0.08), leaves) * (1.0 + 0.5 * worn);
        ground = mix(stone, jungle, smoothstep(0.26, 0.48, level_ + 0.75 * (leaves - 0.5)));
        // Undercut by the sea.
        open_ *= smoothstep(-0.02, 0.07, up);
    } else {
        // Beds of sandstone, each its own red, the hard ones standing out.
        let bed = grit(vec2<f32>(o * 3.0 + 9.0, h * 34.0));
        let thin = grit(vec2<f32>(o * 5.0, h * 95.0 + 4.0));
        ground = mix(vec3<f32>(0.43, 0.17, 0.09), vec3<f32>(0.74, 0.43, 0.25), smoothstep(0.25, 0.75, bed)) * (0.82 + 0.36 * thin) * (1.0 + 0.45 * worn);
        let scrub = smoothstep(0.72, 0.92, level_) * smoothstep(0.35, 0.65, coarse);
        ground = mix(ground, vec3<f32>(0.34, 0.27, 0.15), 0.6 * scrub);
    }
    let lit = u.cloud_lit.rgb;
    let shade = u.cloud_shade.rgb;
    var colour = ground * (shade * 0.72 * open_ + lit * (0.14 * open_ + 0.95 * direct));
    // Surf along its foot; and the haze, thicker low down and further in.
    colour = mix(colour, lit * 0.7, 0.35 * smoothstep(1.6 * pixel, 0.3 * pixel, e));
    let haze = clamp(0.6 * s.b.y * (0.70 + 0.60 * z) + 0.10 * z + 0.14 * exp(-up / 0.3), 0.0, 0.94);
    return vec4<f32>(mix(colour, u.horizon.rgb, haze) * shown, shown);
}

// Land further off behind a coast, low and pale: how high it stands.
fn hinterland(o: f32, n: f32) -> f32 {
    return 0.5 * grit(vec2<f32>(o * 7.0 + 31.0 * n, n)) + 0.3 * grit(vec2<f32>(o * 17.0, 9.0 * n)) + 0.12 * grit(vec2<f32>(o * 43.0, 3.0 * n));
}

// A coast far off along the horizon, at `o` radians along it from its middle
// and elevation `e` (its sine): its colour and how much of the pixel it
// covers; `kind`: `sights::Coast`. `a`: the bearing of its middle, half its
// width, its height as the sine of elevation; `b`: a seed, the haze
// between, seconds, whether snow lies on it; `c`: how much of it shows, how
// far down its image reaches, in its heights, and the stretch of it that comes
// into view: its middle and its width, radians along it; `a.w`: the sine of
// elevation it is drawn up to.
fn coast(s: Shape, kind: i32, o: f32, e: f32) -> vec4<f32> {
    let x = o / s.a.y;
    if (abs(x) >= 1.0) {
        return vec4<f32>(0.0);
    }
    let pixel = u.frame.w * u.optics.x;
    let n = s.b.x;
    let tall = s.a.z;
    let night = u.scene_look.z;
    let side = sign(u.light.x - s.a.x);
    // How much light falls on what faces the ship: the more the further the
    // lamp stands behind her.
    let front = u.light.w * clamp(0.55 - 0.45 * u.light.z, 0.0, 1.0);
    let broad = wave_tile(vec2<f32>(o * 0.9, n));
    let rough = wave_tile(vec2<f32>(o * 5.0, n + 0.4));
    var top = 0.0;
    var colour = vec3<f32>(0.0);
    var lamps = vec3<f32>(0.0);
    let between = 0.6 * s.b.y;
    var haze = between;
    let lit = u.cloud_lit.rgb;
    let shade = u.cloud_shade.rgb;
    if (kind == 0) {
        // Chalk cliffs: sheer and white, in long dips, turf along their top,
        // furrowed down their face, fallen chalk at their foot.
        let ends = smoothstep(1.0, 0.94, abs(x + 0.02 * rough.w));
        top = tall * (0.5 + 0.55 * smoothstep(0.2, 0.75, broad.w) + 0.07 * rough.w) * ends;
        let up = e / max(top, 1e-4);
        let size = 0.34 * tall;
        let face = rock(vec2<f32>(o, 0.55 * e) / size + 40.0 * n, pixel / size, side, front);
        let furrow = grit(vec2<f32>(o * 90.0, e / tall * 1.5));
        let worn = rubble(vec2<f32>(o, e) / pixel, 3.0, side);
        let facing = clamp(0.30 + 0.5 * front + 0.75 * face.x + 1.2 * broad.x * side - 0.33 + 0.55 * worn, 0.12, 1.1);
        let chalk = vec3<f32>(0.93, 0.91, 0.84) * (0.80 + 0.12 * furrow + 0.12 * face.y);
        colour = chalk * (shade * 0.75 + lit * 0.62 * facing);
        // Beds of flint, faint.
        colour *= 1.0 - 0.10 * smoothstep(0.4, 0.9, sin(e / pixel * 0.95 + 9.0 * broad.w)) * smoothstep(0.35, 0.6, grit(vec2<f32>(o * 55.0, e / pixel * 0.15)));
        let scree = smoothstep(0.3, 0.0, up + 0.35 * (rough.w - 0.5));
        colour = mix(colour, vec3<f32>(0.56, 0.55, 0.47) * (shade * 0.7 + lit * 0.35), scree * 0.55);
        let turf = smoothstep(1.7 * pixel + 0.1 * top, 0.5 * pixel, top - e - 0.07 * top * furrow);
        colour = mix(colour, vec3<f32>(0.2, 0.3, 0.1) * (shade * 0.6 + lit * 0.5), turf);
        // A small lighthouse on the down, lit by night.
        let tx = abs(o - 0.36 * s.a.y);
        let tower = top + 0.24 * tall;
        if (tx < 4.0 * pixel && ends > 0.9) {
            let shown = clamp(1.6 - tx / pixel, 0.0, 1.0);
            colour = mix(colour, vec3<f32>(0.9, 0.88, 0.84) * (shade * 0.8 + lit * 0.4), shown * step(top, e));
            top = max(top, tower * step(0.2, shown));
            // It comes round, flares, and goes.
            let turn = 0.5 + 0.5 * sin(s.b.z * 1.26);
            let blink = pow(turn, 12.0) + 0.25 * turn * turn * turn;
            let ly = (e - tower) / pixel;
            lamps += vec3<f32>(1.0, 0.92, 0.7) * exp(-(tx * tx / (pixel * pixel) + ly * ly) * 0.4) * (0.4 + 3.0 * blink) * night;
        }
    } else if (kind == 1) {
        // A port: towers crowding to its middle, low sheds and houses along
        // the water before them, cranes at one end.
        let ends = smoothstep(1.0, 0.8, abs(x));
        let middle = x + 0.25 - 0.5 * fract(n * 7.3);
        let crowd = exp(-middle * middle * 7.0) + 0.35 * exp(-pow((middle - 0.55) * 5.0, 2.0));
        let hill = tall * 0.16 * broad.w * ends;
        var body = vec3<f32>(0.0);
        for (var k = 0; k < 3; k++) {
            // Each row nearer, lower and narrower.
            let g = f32(k);
            let across = (o + 0.31 * g) / (0.0155 - 0.0035 * g);
            let c = floor(across);
            let h = hash22(vec2<f32>(c, g * 17.0 + floor(n * 100.0)));
            let wide = 0.3 + 0.19 * h.y;
            let apart = abs(fract(across) - 0.5);
            let high = hill + tall * ends * mix(0.1 + 0.16 * h.x, 0.14 + 0.9 * h.x * h.x * h.x + 0.16 * h.y, crowd * (1.0 - 0.38 * g));
            // Some step in towards their top; a few carry a mast.
            let step_in = select(1.0, 0.62, h.y > 0.55 && e > high * 0.8);
            let mast = select(0.0, 0.16 * tall, h.x > 0.88 && k < 2 && apart < 0.06);
            if (apart < wide * step_in && e < high || apart < 0.06 && e < high + mast) {
                top = max(top, high + mast);
                let turned = select(0.55, 1.0, (fract(across) - 0.5) * side > -0.08);
                let coat = mix(vec3<f32>(0.42, 0.46, 0.52), vec3<f32>(0.66, 0.58, 0.5), h.y) * (0.75 + 0.4 * h.x);
                body = coat * (shade * 0.55 + lit * (0.16 + 0.42 * front) * turned);
                haze = between * (1.12 - 0.1 * g);
                // Its windows: bands by day, by night some alight.
                let pane = vec2<f32>(o, e) / (pixel * vec2<f32>(3.6, 4.4));
                body *= 0.88 + 0.12 * step(0.45, fract(pane.y));
                let window = hash21(floor(pane) + c * 3.0);
                let at = fract(pane) - 0.5;
                // Few, soft, and most of them dim: more or finer ones glitter
                // as the ship rolls. The rest is a glow up from the streets.
                let awake = smoothstep(0.95 - 0.05 * h.y, 1.0, window);
                lamps = mix(vec3<f32>(1.0, 0.66, 0.34), vec3<f32>(1.0, 0.86, 0.66), h.y) * awake
                    * exp(-dot(at, at) * 7.0) * night * 0.55;
                lamps += vec3<f32>(1.0, 0.60, 0.30) * exp(-e / (0.2 * tall)) * 0.022 * night;
                if (h.x > 0.88 && apart < 0.1) {
                    let ly = (e - high - mast + pixel) / pixel;
                    lamps += vec3<f32>(1.0, 0.1, 0.06) * exp(-ly * ly) * (0.6 + 0.6 * sin(s.b.z * 2.2 + h.y * 6.0)) * night;
                }
            }
        }
        if (e < hill && top <= 0.0) {
            top = hill;
            body = vec3<f32>(0.24, 0.27, 0.22) * (shade * 0.6 + lit * 0.3 * front);
        }
        // The container cranes: a leg either side, the boom out over the
        // water, a mast and its stay.
        let quay = (o - (0.5 + 0.12 * fract(n * 3.1)) * s.a.y) / (0.3 * tall);
        let berth = floor(quay / 1.5);
        if (berth >= 0.0 && berth < 4.0) {
            let q = vec2<f32>(quay - berth * 1.5 - 0.6, e / (0.3 * tall));
            let w = pixel / (0.3 * tall);
            let legs = max(abs(abs(q.x) - 0.2) - 0.02, q.y - 0.8);
            let boom = max(abs(q.y - 0.8) - 0.035, abs(q.x + 0.15) - 0.62);
            let mast = max(abs(q.x - 0.2) - 0.02, abs(q.y - 1.0) - 0.22);
            let stay = max(abs(q.y - 1.2 + (0.2 - q.x) * 0.42) - 0.015, abs(q.x + 0.25) - 0.45);
            let shown = cover(min(min(legs, boom), min(mast, stay)), w);
            if (shown > 0.3) {
                body = mix(body, vec3<f32>(0.62, 0.2, 0.13) * (shade * 0.6 + lit * 0.45), shown);
                top = max(top, e + pixel);
            }
        }
        colour = body;
        // Quay lights along the water, and the glow over it all.
        let berths = floor(o / 0.034);
        let post = o - (berths + 0.3 + 0.4 * hash21(vec2<f32>(berths, floor(n * 100.0)))) * 0.034;
        let py = e - 1.5 * pixel;
        lamps += vec3<f32>(1.0, 0.68, 0.32) * exp(-(post * post + py * py) / (2.0 * pixel * pixel)) * 0.6 * night * ends;
        lamps += vec3<f32>(1.0, 0.55, 0.25) * exp(-e / (0.5 * tall)) * 0.022 * night * ends;
    } else if (kind == 2) {
        // Mountains, range behind range, fading; snow on the high ones.
        let ends = smoothstep(1.0, 0.45, abs(x));
        let folds = wave_tile(vec2<f32>(o * 1.7, n + 0.13)).w;
        let spurs = wave_tile(vec2<f32>(o * 4.1, n + 0.71)).w;
        let peaks = (1.0 - 2.2 * abs(folds - 0.47)) * 0.62 + (1.0 - 2.2 * abs(spurs - 0.47)) * 0.24;
        let back = tall * ends * (0.12 + peaks * (0.55 + 0.75 * broad.w) + 0.07 * rough.w);
        let low = wave_tile(vec2<f32>(o * 1.5, n + 0.57));
        let fore = tall * smoothstep(1.0, 0.75, abs(x)) * (0.1 + 0.5 * low.w * low.w + 0.06 * rough.w);
        top = max(min(back, 1.06 * tall), fore);
        if (e > top + pixel) {
            return vec4<f32>(0.0);
        }
        let near = e < fore;
        // Their faces, spurs and gullies running down off the crest.
        let down = (top - e) * 9.0;
        let face = wave_tile(vec2<f32>(o * 5.5 + down * 0.35, down * 0.5 + n));
        let size = 0.22 * tall;
        let crag = rock(vec2<f32>(o + 0.5 * (face.w - 0.5) * (top - e), 0.7 * (top - e)) / size + 40.0 * n, pixel / size, side, front);
        let worn = rubble(vec2<f32>(o, e) / pixel + select(0.0, 70.0, near), 2.2, side);
        let facing = clamp(mix(0.30 + 0.5 * front, crag.x, 0.65) + 1.6 * face.x * side + 0.5 * worn, 0.05, 1.1);
        let wooded = vec3<f32>(0.17, 0.22, 0.14);
        let bare = vec3<f32>(0.36, 0.33, 0.31);
        let high = e / tall + 0.35 * (face.w - 0.5) + 0.12 * crag.z + 0.28 * worn;
        var ground = select(mix(wooded, bare, smoothstep(0.25, 0.6, high)), wooded, near);
        ground = mix(ground, vec3<f32>(0.92, 0.95, 1.0), smoothstep(0.64, 0.80, high + 0.42 * s.b.w));
        colour = ground * mix(0.7, 1.0, crag.y) * (shade * 0.6 + lit * 0.8 * facing);
        haze = select(mix(haze, 1.0, 0.3), haze, near);
        // Villages at their foot by night.
        let c = floor(o / 0.004);
        let h = hash22(vec2<f32>(c, floor(n * 100.0)));
        let at = vec2<f32>(fract(o / 0.004) - 0.5, (e - pixel * (1.0 + 4.0 * h.y)) / 0.004);
        lamps = vec3<f32>(1.0, 0.75, 0.42) * 0.7 * exp(-dot(at, at) * 9.0) * step(0.9, h.x) * step(0.45, low.w) * night * ends;
    } else if (kind == 3) {
        // Islands strung along the horizon, the farther paler: green heads
        // over pale beaches.
        let far = smoothstep(0.4, 0.66, wave_tile(vec2<f32>(o * 1.3, n + 0.31)).w);
        let near = smoothstep(0.43, 0.62, wave_tile(vec2<f32>(o * 1.9, n + 0.77)).w);
        let ends = smoothstep(1.0, 0.8, abs(x));
        let a = tall * 0.95 * sqrt(far) * (0.35 + 0.75 * broad.w + 0.3 * rough.w) * ends;
        let b = tall * 0.6 * sqrt(near) * (0.65 + 0.35 * rough.w) * ends;
        top = max(a, b);
        let fore = e < b;
        if (e > top + pixel) {
            return vec4<f32>(0.0);
        }
        // Wooded gullies down off the crest, a bare crag here and there.
        let down = (top - e) * 11.0;
        let face = wave_tile(vec2<f32>(o * 9.0 + down * 0.4, down * 0.7 + n));
        let facing = clamp(0.32 + 0.5 * front + (1.9 * face.x + 0.9 * rough.x) * side + 0.55 * rubble(vec2<f32>(o, e) / pixel, 1.4, side), 0.0, 1.0);
        let crag = smoothstep(0.58, 0.7, face.w + 0.25 * e / tall);
        let ground = mix(vec3<f32>(0.17, 0.27, 0.13), vec3<f32>(0.42, 0.38, 0.32), 0.7 * crag);
        colour = ground * (shade * 0.6 + lit * 0.75 * facing);
        let beach = smoothstep(2.4 * pixel, 1.0 * pixel, e);
        colour = mix(colour, vec3<f32>(0.82, 0.74, 0.56) * (shade * 0.6 + lit * 0.5), beach * select(0.4, 0.85, fore));
        haze = select(mix(haze, 1.0, 0.4), haze, fore);
    } else if (kind == 5) {
        // A fjord: the flanks of mountains coming down to it from either
        // side, one behind another towards the gap, and the peaks that close
        // it off; waterfalls down the nearer ones.
        let gap = 0.10 * (fract(n * 7.3) - 0.5);
        var wall = 0.0;
        var g = 0.0;
        var way = 1.0;
        for (var k = 0; k < 5; k++) {
            let f = f32(k);
            // Its own skyline: peaks and shoulders; what is finer than that is
            // lost at such a distance.
            let at = o * 6.5 + 13.7 * f + 40.0 * n;
            let folds = vec2<f32>(2.0 * noise(vec2<f32>(at, f)) - 1.0, 2.0 * noise(vec2<f32>(at * 2.1, f + 5.0)) - 1.0);
            // Ridges, their crests worn round.
            let crests = 1.0 - sqrt(folds * folds + vec2<f32>(0.012, 0.03));
            let peaks = 0.66 * crests.x + 0.24 * crests.y + 0.10 * noise(vec2<f32>(at * 4.3, f + 9.0));
            var high = tall * (0.34 + 0.62 * peaks);
            let from_ = select(-1.0, 1.0, k % 2 == 1);
            if (k > 0) {
                // Down to the water where the fjord goes in behind it: steep,
                // and easing off into a point.
                let short = (o - gap) * from_ - 0.012 + 0.052 * (f - 1.0) + 0.02 * (peaks - 0.5);
                let inward = max(short + 0.075 * (4.0 - f) - 0.225 + 0.10 * (4.0 - f) * 0.2, 0.0);
                high = tall * (1.06 - 0.05 * f) * (0.46 + 0.72 * peaks) * (1.0 - exp(-pow(inward * (8.5 - 0.6 * f), 0.82)));
            }
            high *= smoothstep(1.0, 0.72, abs(x));
            top = max(top, high);
            if (e < high) {
                wall = high;
                g = f;
                way = from_;
            }
        }
        if (e > top + pixel) {
            return vec4<f32>(0.0);
        }
        wall = max(wall, 1e-4);
        let up = e / wall;
        // Streaked straight down, and split by a gully here and there.
        let size = 0.26 * tall;
        // Its gullies run down with the flank.
        let p = vec2<f32>(o + way * e * (0.12 + 0.5 * noise(vec2<f32>(o * 15.0, g))), 0.6 * e) / size + vec2<f32>(9.0 * g, 40.0 * n);
        let worn = rubble(vec2<f32>(o + 0.45 * way * e, e) / pixel + 50.0 * g, 2.6, side);
        var face = rock(p, pixel / size, side, front);
        face = vec3<f32>(mix(0.33 + 0.42 * front, face.x, 0.6) * (1.0 + 0.9 * worn), mix(1.0, face.y, 0.65), face.z);
        let gully = grit(p * vec2<f32>(0.6, 0.35) + 5.0);
        let green = clamp(smoothstep(0.55, 0.15, up + 0.7 * (gully - 0.5)) * (0.6 + face.z), 0.0, 0.9);
        var ground = mix(vec3<f32>(0.25, 0.25, 0.26), vec3<f32>(0.44, 0.41, 0.38), grit(p * 1.9)) * (0.5 + 0.5 * face.y);
        ground = mix(ground, vec3<f32>(0.15, 0.22, 0.11), green);
        // Snow above, lying where it can.
        let snow = smoothstep(0.66, 0.86, e / tall + 0.35 * (grit(p * 1.2 + 2.0) - 0.5) + 0.22 * s.b.w + 0.12 * face.z
            + 0.30 * worn);
        ground = mix(ground, vec3<f32>(0.9, 0.94, 1.0), snow * (0.55 + 0.45 * face.y));
        colour = ground * (shade * 0.6 + lit * 0.85 * face.x);
        // The falls: a thread from under the brink, finding its way down,
        // fainter here and there, wider at its foot.
        let stretch = 0.17;
        let c = floor(o / stretch);
        let h = hash22(vec2<f32>(c, floor(n * 100.0) + g));
        let wander = 0.009 * (noise(vec2<f32>(up * (2.2 + h.x), 9.0 * h.y)) - 0.5) + 0.16 * way * (0.8 * wall - e);
        let thread = abs(o - (c + 0.25 + 0.5 * h.x) * stretch - wander) / (pixel * (0.9 + 0.9 * (1.0 - up)));
        let fall = exp(-thread * thread) * step(0.5, h.y) * step(0.42 * tall, wall) * step(1.5, g) * smoothstep(0.84, 0.60, up)
            * mix(0.55, 1.0, grit(vec2<f32>(e / pixel * 0.16, 5.0 * h.x)));
        colour = mix(colour, shade * 0.6 + lit * 0.6, 0.42 * fall);
        // Paler where it meets the sky or the next behind: no hard edge so
        // far off.
        haze = mix(haze, 1.0, 0.56 - 0.12 * g);
        haze = mix(haze, 1.0, 0.30 * smoothstep(3.0 * pixel, 0.0, wall - e));
        let a = vec2<f32>(fract(o / 0.09) - 0.5, (e - 2.0 * pixel) / 0.09);
        let k = hash22(vec2<f32>(floor(o / 0.09), 3.0 + floor(n * 100.0)));
        lamps = vec3<f32>(1.0, 0.74, 0.42) * exp(-dot(a, a) * 0.0081 / (pixel * pixel) * 0.6) * step(0.5, k.x) * night * 0.7;
    } else if (kind == 6) {
        // A glacier's front: a wall of ice, cracked down its face, blue in
        // its cracks; the ice behind it rising to white peaks.
        let ends = smoothstep(1.0, 0.85, abs(x));
        let block = noise(vec2<f32>(o * 21.0, 9.0 * n));
        let front_ = tall * ends * (0.34 + 0.20 * noise(vec2<f32>(o * 6.0, 5.0 * n)) + 0.10 * block);
        // Long snowfields and worn crests.
        let crest = vec2<f32>(2.0 * noise(vec2<f32>(o * 9.0, 17.0 * n)) - 1.0, 2.0 * noise(vec2<f32>(o * 21.0, 29.0 * n)) - 1.0);
        let worn = 1.0 - sqrt(crest * crest + vec2<f32>(0.008, 0.03));
        let field = tall * ends * (0.36 + smoothstep(0.30, 0.75, noise(vec2<f32>(o * 5.0, 23.0 * n))) * (0.62 * worn.x + 0.20 * worn.y) + 0.10 * worn.x);
        top = max(front_, min(field, 1.2 * tall));
        if (e > top + pixel) {
            return vec4<f32>(0.0);
        }
        let snow = vec3<f32>(0.90, 0.95, 1.0);
        if (e < front_) {
            let up = e / max(front_, 1e-4);
            // Its cracks, uneven in width and depth, run together so far off.
            let c = vec2<f32>(o * 95.0 + 0.35 * grit(vec2<f32>(o * 30.0, e / tall * 5.0)), e / tall * 0.9);
            let crack = 0.65 * grit(c) + 0.35 * grit(c * vec2<f32>(2.3, 1.7) + 7.0);
            let split = rubble(vec2<f32>(o, e) / pixel, 3.6, side);
            let deep = clamp(smoothstep(0.60, 0.26, crack) * (0.5 + 0.5 * block) - 0.5 * split, 0.0, 1.0);
            let facing = clamp(0.45 + 0.45 * front + 0.5 * (crack - 0.5) + 0.8 * split, 0.1, 1.1);
            let ice = mix(mix(vec3<f32>(0.62, 0.80, 0.90), snow, smoothstep(0.35, 1.0, up)), vec3<f32>(0.24, 0.52, 0.68), 0.5 * deep);
            colour = ice * (shade * 0.75 + lit * 0.6 * facing);
            // Undercut and dark at the water.
            colour *= 0.55 + 0.45 * smoothstep(0.0, 4.0 * pixel, e);
        } else {
            let c = vec2<f32>(o * 34.0 + 1.6 * e / tall * side, e / tall * 2.6 + 11.0 * n);
            let slope = grit(c);
            let facing = clamp(0.45 + 0.4 * front + 1.3 * (slope - grit(c + vec2<f32>(0.35 * side, 0.15))) + 0.45 * rubble(vec2<f32>(o, e) / pixel, 0.8, side), 0.1, 1.0);
            let bare = smoothstep(0.60, 0.85, slope + 0.25 * (e / tall - 0.8));
            colour = mix(snow, vec3<f32>(0.42, 0.45, 0.52), 0.5 * bare) * (shade * 0.7 + lit * 0.6 * facing);
            haze = mix(haze, 1.0, 0.26 + 0.25 * smoothstep(3.0 * pixel, 0.0, top - e));
        }
    } else if (kind == 7) {
        // Sea stacks: a headland falling away to low land, an arch worn
        // through its nose, and what the sea has left standing off it.
        let way = select(-1.0, 1.0, fract(n * 5.7) > 0.5);
        let q = x * way;
        let r = o / (0.30 * tall);
        let jag = grit(vec2<f32>(r * 1.6, 5.0 * n)) - 0.5 + 0.22 * (grit(vec2<f32>(r * 3.4, 9.0 * n)) - 0.5);
        // Its brow, highest near the nose; the nose itself sheer and broken.
        let nose = -0.10 + 0.035 * (grit(vec2<f32>(e / tall * 5.0, 7.0 * n)) - 0.5) - 0.045 * e / tall;
        let brow = 0.34 + 0.52 * smoothstep(-0.95, -0.32, q) - 0.16 * smoothstep(-0.30, -0.08, q);
        let land = tall * (brow + 0.13 * jag) * smoothstep(-1.0, -0.72, q) * step(q, nose);
        let rim = vec2<f32>((q + 0.215) / 0.052, e / (0.40 * tall) + 0.12);
        let hole = length(rim * vec2<f32>(1.0, 1.0 - 0.12 * rim.x)) + 0.35 * (grit(vec2<f32>(r * 3.0, e / tall * 9.0)) - 0.5);
        top = land * step(1.0, hole);
        var cap = land;
        var number = 0.0;
        for (var k = 0; k < 5; k++) {
            let f = f32(k);
            let h = hash22(vec2<f32>(f + 3.0, floor(n * 100.0)));
            let at = 0.02 + 0.055 * f * f * 0.62 + 0.11 * f + 0.05 * h.x;
            // Tall by the nose, then lower, the last mere rocks awash.
            let high = tall * (0.92 - 0.21 * f + 0.22 * (h.y - 0.5));
            let half = 0.030 + 0.030 * h.x + 0.006 * f;
            let off = (q - at) / half;
            // Steep to seaward, easier behind; never the same both sides.
            let flank = abs(off + 0.25 * (h.y - 0.5)) + 0.42 * jag;
            let head = max(high, 0.09 * tall) * (1.0 - smoothstep(0.28 + 0.2 * h.x, 1.05, flank)) * (1.0 + 0.16 * jag + 0.16 * off * (h.x - 0.5));
            if (head > top && e < head + pixel) {
                top = head;
                cap = head;
                number = f + 1.0;
            }
        }
        // Rocks fallen at their feet.
        let awash = tall * 0.085 * smoothstep(0.50, 0.85, grit(vec2<f32>(r * 5.0, 2.0 * n))) * smoothstep(0.95, 0.6, abs(q)) * step(-0.8, q);
        top = max(top, awash);
        let far = 0.30 * tall * hinterland(o, n) * smoothstep(0.35, -0.2, q) * smoothstep(1.0, 0.7, abs(x));
        if (e > max(top, far) + pixel) {
            return vec4<f32>(0.0);
        }
        if (e > top && hole > 1.0 || top <= 0.0 || hole <= 1.0 && e > awash && number < 0.5) {
            top = far;
            colour = vec3<f32>(0.24, 0.29, 0.19) * (shade * 0.6 + lit * 0.4);
            haze = mix(haze, 1.0, 0.55);
        } else {
            let p = vec2<f32>(o, e) / (0.24 * tall) + vec2<f32>(5.0 * number, 40.0 * n);
            let face = rock(p, pixel / (0.24 * tall), side, front);
            // Beds a little out of level, some hard, some worn back.
            let beds = grit(vec2<f32>(0.6 * p.x + number, (e / tall + 0.22 * o) * 21.0));
            var stone = mix(vec3<f32>(0.27, 0.23, 0.20), vec3<f32>(0.50, 0.42, 0.33), 0.55 * beds + 0.45 * grit(p * 2.3));
            stone *= 0.45 + 0.55 * face.y;
            // Turf where it is level enough, and birds' white on the ledges.
            let under = (cap - e) / tall;
            let turf = smoothstep(0.17, 0.03, under + 0.13 * (grit(p * 3.0) - 0.5)) * smoothstep(0.1, 0.3, cap / tall) + 0.45 * face.z * smoothstep(0.5, 0.1, under);
            stone = mix(stone, vec3<f32>(0.70, 0.69, 0.64), 0.30 * face.z * smoothstep(0.12, 0.3, under));
            stone = mix(stone, mix(vec3<f32>(0.19, 0.25, 0.10), vec3<f32>(0.33, 0.33, 0.15), grit(p * 1.3 + 4.0)), clamp(turf, 0.0, 0.9));
            // Weed and wet up to the tide's line.
            stone *= 0.42 + 0.58 * smoothstep(0.03, 0.11, e / tall + 0.05 * (grit(p * 2.0) - 0.5));
            // The arch's far wall is in its own shade.
            stone *= mix(0.5, 1.0, smoothstep(1.0, 1.22, hole + 0.12 * rim.x * way * side));
            colour = stone * (1.0 + 0.5 * rubble(vec2<f32>(o, e) / pixel, 1.7, side)) * (shade * 0.62 + lit * 0.85 * face.x);
        }
        // Surf round them, in patches.
        let surf = smoothstep(0.40, 0.75, grit(vec2<f32>(r * 3.1 + 0.05 * s.b.z, 1.0))) * smoothstep(3.0 * pixel, 0.8 * pixel, e);
        colour = mix(colour, shade * 0.4 + lit * 0.6, 0.75 * surf);
    } else if (kind == 8) {
        // A palm beach: white sand, a green thicket, palms leaning over it,
        // a few thatched huts.
        let ends = smoothstep(1.0, 0.75, abs(x));
        let sand = tall * (0.12 + 0.07 * broad.w) * ends;
        let bush = tall * (0.06 + 0.20 * smoothstep(0.36, 0.58, broad.w)) * (0.55 + 0.7 * wave_tile(vec2<f32>(o * 14.0, n)).w) * ends;
        top = sand + bush;
        let leaf = wave_tile(vec2<f32>(o * 30.0, e * 30.0 + n));
        let green = vec3<f32>(0.13, 0.27, 0.10) * (0.7 + 0.6 * leaf.w) * (shade * 0.6 + lit * (0.35 + 0.35 * front));
        colour = select(green, vec3<f32>(0.93, 0.87, 0.70) * (shade * 0.65 + lit * (0.4 + 0.3 * front)), e < sand);
        for (var k = 0; k < 2; k++) {
            let f = f32(k);
            let stretch = 0.036 + 0.009 * f;
            let c = floor(o / stretch + 0.4 * f);
            let h = hash22(vec2<f32>(c, 7.0 * f + floor(n * 100.0)));
            // Where it stands, all of it in its own stretch of the beach.
            let mid = (c - 0.4 * f + 0.5 + 0.18 * (h.y - 0.65)) * stretch;
            if (h.y < 0.3 || abs(mid) > 0.84 * s.a.y) {
                continue;
            }
            let high = tall * (0.55 + 0.42 * h.x);
            let up = (e - 0.5 * sand) / high;
            // The trunk, curving over the way it leans.
            let lean = (h.x - 0.4) * 0.28 * high;
            let from_ = o - mid + 0.5 * lean;
            let trunk = max(abs(from_ - lean * up * up) - 0.7 * pixel, max(-up, up - 1.0) * high);
            // Its fronds, arching out and down.
            let p = vec2<f32>(from_ - lean, e - 0.5 * sand - high) / (0.27 * high);
            let droop = vec2<f32>(p.x, p.y + 0.55 * p.x * p.x);
            let r = length(droop);
            let spread = 0.35 + 0.65 * abs(cos(2.5 * atan2(droop.y, droop.x) + 6.0 * h.x));
            let crown = (r - spread) * 0.27 * high * 0.6;
            let shown = cover(min(trunk, crown), pixel);
            if (shown > 0.05) {
                let bark = select(vec3<f32>(0.30, 0.24, 0.17), vec3<f32>(0.15, 0.29, 0.10), crown < trunk);
                let under = select(colour, u.horizon.rgb, e > top);
                colour = mix(under, bark * (shade * 0.6 + lit * (0.35 + 0.3 * clamp(p.y + 0.5, 0.0, 1.0))), shown);
                top = max(top, e + pixel);
            }
        }
        // The huts, a lamp in each by night.
        let stretch = 0.10;
        let c = floor(o / stretch);
        let h = hash22(vec2<f32>(c, 40.0 + floor(n * 100.0)));
        let m = vec2<f32>(o - (c + 0.2 + 0.6 * h.x) * stretch, e - 0.7 * sand) / (0.24 * tall);
        let roof = max(abs(m.x) - 0.75 + 0.75 * (m.y - 0.35), max(0.35 - m.y, m.y - 1.0));
        let hut = max(abs(m.x) - 0.45, max(-m.y, m.y - 0.36));
        let shown = cover(min(roof, hut), pixel / (0.24 * tall)) * step(0.5, h.y) * step(0.6, ends);
        if (shown > 0.05) {
            let straw = select(vec3<f32>(0.34, 0.25, 0.17), vec3<f32>(0.58, 0.47, 0.28), roof < hut);
            colour = mix(select(colour, u.horizon.rgb, e > top), straw * (shade * 0.6 + lit * 0.5), shown);
            top = max(top, e + pixel);
        }
        let glow = length(m - vec2<f32>(0.0, 0.2)) * 0.24 * tall / pixel;
        lamps = vec3<f32>(1.0, 0.66, 0.30) * exp(-glow * glow * 0.35) * step(0.5, h.y) * night * 0.9;
        // The shallows before it.
        colour = mix(colour, vec3<f32>(0.25, 0.72, 0.68) * (shade * 0.5 + lit * 0.5), 0.6 * smoothstep(1.3 * pixel, 0.5 * pixel, e));
    } else if (kind == 9) {
        // A desert shore: dunes behind dunes, each with a sharp crest, one
        // side lit and the other in shade; bare hills far behind.
        let ends = smoothstep(1.0, 0.6, abs(x));
        let far = tall * ends * (0.55 + 0.6 * smoothstep(0.3, 0.8, wave_tile(vec2<f32>(o * 1.4, n + 0.5)).w) + 0.05 * rough.w);
        top = far;
        let hill = clamp(0.35 + 0.4 * front + 1.4 * wave_tile(vec2<f32>(o * 8.0 + e * 6.0, e * 5.0 + n)).x * side, 0.05, 1.0);
        colour = vec3<f32>(0.50, 0.36, 0.28) * (shade * 0.6 + lit * 0.6 * hill);
        var back = 0.45;
        for (var k = 0; k < 3; k++) {
            let f = f32(k);
            let long = 0.25 - 0.045 * f;
            let bend = wave_tile(vec2<f32>(o * 1.3, n + 0.21 * f)).w;
            let t = o / long + 0.37 * f + 0.8 * bend;
            let on = fract(t);
            // Up its long back, and down the steep side.
            let rise = on / 0.68;
            let drop = (1.0 - on) / 0.32;
            let h = hash21(vec2<f32>(floor(t), f + floor(n * 100.0)));
            let ridge = min(rise, drop);
            let high = tall * ends * (0.62 - 0.17 * f) * (0.35 + (0.4 + 0.35 * h) * ridge * (1.6 - 0.6 * ridge));
            top = max(top, high);
            if (e < high) {
                // The crest's shaded side winds down the face from its top.
                let wind = 0.68 + 0.16 * (1.0 - e / high) * sin(9.0 * e / tall + 6.0 * h);
                let steep = smoothstep(wind - 0.02, wind + 0.02, on);
                let ripple = wave_tile(vec2<f32>(o * 26.0, e * 40.0 + n)).w;
                let light = mix(0.75, 0.28, select(1.0 - steep, steep, side < 0.0)) + 0.1 * (ripple - 0.5);
                colour = vec3<f32>(0.86, 0.60, 0.36) * (shade * 0.6 + lit * light * (0.6 + 0.4 * front));
                back = 0.28 - 0.14 * f;
            }
        }
        if (e > top + pixel) {
            return vec4<f32>(0.0);
        }
        haze = mix(haze, 1.0, back);
    } else if (kind == 10) {
        // An old town up the side of a wooded hill: roofed houses crowding
        // round the harbour, thinning out above, trees between them, a church
        // over the roofs; and the hills going on behind.
        let middle = x - 0.16 * (fract(n * 7.3) - 0.5);
        let ends = smoothstep(1.0, 0.72, abs(x));
        let roll = noise(vec2<f32>(o * 11.0, 13.0 * n)) - 0.5;
        let spur = 0.55 * exp(-pow((middle + 0.10) * 2.1, 2.0)) + 0.34 * exp(-pow((middle - 0.42) * 3.2, 2.0)) + 0.24 * exp(-pow((middle + 0.62) * 3.6, 2.0));
        let trees = 0.026 * noise(vec2<f32>(o / pixel * 0.25, 3.0));
        let hill = tall * ends * (0.10 + spur * (1.0 + 0.35 * roll) + 0.08 * roll + trees);
        let far = tall * ends * (0.16 + 0.75 * hinterland(o * 0.8, n + 0.4));
        top = max(hill, far);
        if (e > top + 9.0 * pixel) {
            return vec4<f32>(0.0);
        }
        let p = vec2<f32>(o, e) / pixel;
        // The woods: round crowns, lit from one side, olive and dark; bare
        // ground and terraces here and there.
        let crown = grit(p * vec2<f32>(0.30, 0.42)) + 0.5 * grit(p * 0.75);
        let beyond = grit((p - vec2<f32>(1.3 * side, -0.9)) * vec2<f32>(0.30, 0.42)) + 0.5 * grit((p - vec2<f32>(1.3 * side, -0.9)) * 0.75);
        let dappled = clamp(0.40 + 0.35 * front + 0.9 * (crown - beyond) + 0.9 * (grit(vec2<f32>(o * 26.0 + e * 14.0 * side, 6.0)) - 0.5), 0.08, 1.0);
        let dry = smoothstep(0.56, 0.72, grit(p * vec2<f32>(0.06, 0.13) + 9.0 * n));
        var ground = mix(vec3<f32>(0.13, 0.19, 0.09), vec3<f32>(0.24, 0.27, 0.14), grit(p * 0.11 + 2.0));
        ground = mix(ground, vec3<f32>(0.45, 0.39, 0.27) * (0.8 + 0.2 * step(0.35, fract(p.y / 4.0 + 0.6 * roll))), 0.75 * dry);
        colour = ground * (shade * 0.6 + lit * 0.85 * dappled);
        if (e > hill) {
            colour = vec3<f32>(0.21, 0.26, 0.18) * (shade * 0.6 + lit * 0.45);
            haze = mix(haze, 1.0, 0.5);
        }
        // The houses, from those furthest up to those at the water, each
        // before the last: rows that wander with the ground, no two alike.
        let tier = 5.2;
        let bend = 5.0 * (grit(vec2<f32>(p.x * 0.035, 4.0 * n)) - 0.5) + 2.2 * (grit(vec2<f32>(p.x * 0.11, 2.0)) - 0.5);
        let row_ = floor((p.y - bend) / tier);
        for (var k = 1; k >= -2; k--) {
            let r = max(row_ + f32(k), -1.0);
            let long = 8.0 + 1.5 * sin(r * 5.1);
            let across = (p.x + 3.7 * r * r) / long;
            let c = floor(across);
            let h = hash22(vec2<f32>(c, r + 3.0 + floor(n * 100.0)));
            let h2 = hash22(vec2<f32>(c + 41.0, r + 17.0));
            // The ground under it, taken at its middle.
            let mid = (c + 0.5) * long - 3.7 * r * r;
            let lie = 5.0 * (grit(vec2<f32>(mid * 0.035, 4.0 * n)) - 0.5) + 2.2 * (grit(vec2<f32>(mid * 0.11, 2.0)) - 0.5);
            let foot = max((r + 0.35 * h2.x) * tier + lie, 0.5);
            let where_ = mid * pixel / s.a.y - 0.16 * (fract(n * 7.3) - 0.5);
            let height_ = foot * pixel / tall;
            // Thick by the harbour, straggling up the hill and along the shore.
            let town = 1.25 * exp(-pow((where_ + 0.10) * 2.7, 2.0)) - 1.05 * height_ + 0.45 * (grit(vec2<f32>(mid * 0.05, foot * 0.09)) - 0.5);
            let half = 2.3 + 1.7 * h.y;
            let q = vec2<f32>(p.x - mid - (h2.y - 0.5) * 2.4, p.y - foot);
            if (h.x > clamp(town, 0.0, 0.93) || (foot + 4.0) * pixel > hill || abs(q.x) > half + 1.0) {
                continue;
            }
            let walls = 3.0 + 2.6 * h2.x + select(0.0, 1.6, height_ < 0.12);
            // A roof along the street or its gable to the sea.
            let gable = h2.y > 0.62;
            let pitch = select(1.5 * clamp((half + 0.5 - abs(q.x)) * 0.8, 0.0, 1.0), 0.55 * (half + 0.4 - abs(q.x)), gable);
            let body = max(abs(q.x) - half, q.y - walls);
            let roof = max(abs(q.x) - half - 0.5, max(walls - q.y, q.y - walls - pitch));
            // What grows before it hides its foot.
            let bush = 1.7 * grit(vec2<f32>(p.x * 0.55, r)) - 0.35;
            let shown = max(cover(body, 1.0), cover(roof, 1.0)) * smoothstep(bush - 0.5, bush + 0.5, q.y + select(0.0, 9.0, r < 1.0));
            if (shown < 0.05) {
                continue;
            }
            let tone = fract(h.x * 13.0 + h2.x * 5.0);
            var wall = mix(vec3<f32>(0.82, 0.77, 0.67), vec3<f32>(0.80, 0.62, 0.45), smoothstep(0.35, 0.75, tone));
            wall = mix(wall, vec3<f32>(0.78, 0.52, 0.42), step(0.86, tone));
            // One side of a house turned away from the sun.
            let turned = smoothstep(-0.2, 0.2, (q.x + (h.y - 0.6) * half * 1.2 * side) * side);
            // Shutters, a floor over another, too small to see but as a tone.
            let sill = abs(fract(q.y / 2.3) - 0.5) - 0.2;
            let bay = abs(fract((q.x + half) / 1.9) - 0.5) - 0.17;
            wall *= 1.0 - 0.36 * cover(max(sill, bay) * 2.0, 1.0) * step(q.y, walls - 0.6);
            var shine_ = wall * (shade * 0.62 + lit * mix(0.13, 0.30 + 0.38 * front, turned));
            if (q.y > walls) {
                let tile = mix(vec3<f32>(0.55, 0.30, 0.20), vec3<f32>(0.62, 0.42, 0.30), h2.x);
                shine_ = tile * (shade * 0.6 + lit * mix(0.28, 0.58, select(0.7, step(0.0, q.x * side), gable)));
            }
            // In the shade of its eaves, and of the trees at its foot.
            shine_ *= mix(0.72, 1.0, smoothstep(0.0, 1.8, q.y - bush)) * (1.0 - 0.3 * exp(-pow(q.y - walls + 0.4, 2.0) * 3.0));
            colour = mix(select(colour, u.horizon.rgb, e > top), shine_, shown);
            haze = between;
            let pane = vec2<f32>(q.x - (h2.x - 0.5) * half, q.y - 1.9);
            lamps = mix(lamps, vec3<f32>(0.0), shown) + vec3<f32>(1.0, 0.66, 0.32) * exp(-dot(pane, pane) * 0.5) * step(0.88, fract(h2.y * 7.0 + h.y * 3.0)) * night * 0.6;
        }
        // The church: its nave, its tower and a small dome, over the roofs.
        let c = p - vec2<f32>((0.16 * (fract(n * 7.3) - 0.5) - 0.06) * s.a.y, 0.27 * tall) / pixel;
        let nave = max(abs(c.x - 5.5) - 5.0, max(-c.y, c.y - 6.0 - 0.45 * (5.4 - abs(c.x - 5.5))));
        let bell = max(abs(c.x + 1.4) - 1.8, max(-c.y, c.y - 14.0));
        let spire = max(abs(c.x + 1.4) - 0.62 * (17.6 - c.y), max(14.0 - c.y, c.y - 17.6));
        let church = min(nave, min(bell, spire));
        let shown = cover(church, 1.0) * smoothstep(0.0, 2.6, c.y - 1.5 * grit(vec2<f32>(p.x * 0.5, 1.0)));
        if (shown > 0.05) {
            let roofed = spire <= min(nave, bell) || c.y > 6.0 && nave < bell;
            let open_ = max(abs(c.x + 1.4) - 0.6, abs(c.y - 11.6) - 1.1);
            var wall = select(vec3<f32>(0.86, 0.80, 0.68), vec3<f32>(0.54, 0.32, 0.22), roofed) * (1.0 - 0.6 * cover(open_, 1.0));
            wall *= shade * 0.62 + lit * mix(0.2, 0.62, smoothstep(-0.5, 0.5, (c.x + 1.4) * side));
            colour = mix(select(colour, u.horizon.rgb, e > top), wall, shown);
            top = max(top, select(0.0, e + pixel, shown > 0.4));
            haze = between;
            lamps *= 1.0 - shown;
        }
        // The quay, stone, with boats drawn up along it.
        let harbour = smoothstep(0.42, 0.30, abs(middle + 0.10));
        let quay = smoothstep(2.6 * pixel, 1.6 * pixel, e) * harbour;
        colour = mix(colour, vec3<f32>(0.50, 0.46, 0.40) * (shade * 0.55 + lit * 0.4), 0.85 * quay);
        // Else a rocky foot.
        colour = mix(colour, vec3<f32>(0.40, 0.36, 0.30) * (shade * 0.6 + lit * (0.2 + 0.5 * grit(p * 0.6))), (1.0 - harbour) * smoothstep(1.5, 0.5, p.y / (1.0 + 4.0 * grit(vec2<f32>(p.x * 0.2, 5.0)))));
        let post = p.x - (floor(p.x / 21.0) + 0.3 + 0.4 * hash21(vec2<f32>(floor(p.x / 21.0), 2.0))) * 21.0;
        lamps += vec3<f32>(1.0, 0.70, 0.36) * exp(-(post * post + (p.y - 2.5) * (p.y - 2.5)) * 0.5) * 0.7 * night * harbour;
        lamps += vec3<f32>(1.0, 0.6, 0.3) * exp(-e / (0.25 * tall)) * harbour * 0.02 * night;
    } else if (kind == 11) {
        // A wind farm out at sea: white turbines in two rows, turning, a red
        // lamp on each by night. No land under them.
        for (var k = 0; k < 2; k++) {
            let f = f32(k);
            let stretch = 0.080 + 0.045 * f;
            let c = floor(o / stretch + 0.3 * f);
            let h = hash22(vec2<f32>(c, f * 5.0 + floor(n * 100.0)));
            let scale = tall * (0.62 + 0.38 * f);
            let m = vec2<f32>(o - (c - 0.3 * f + 0.5 + 0.16 * (h.x - 0.5)) * stretch, e) / scale;
            if (abs((o - m.x * scale) / s.a.y) > 0.92) {
                continue;
            }
            let w = pixel / scale;
            let hub = m - vec2<f32>(0.0, 0.64);
            let tower = max(abs(m.x) - 0.011 - 0.012 * (0.64 - m.y), max(-m.y, m.y - 0.64));
            let base = max(abs(m.x) - 0.034, max(-m.y, m.y - 0.07));
            let nacelle = max(abs(hub.x) - 0.024, abs(hub.y) - 0.018);
            var dist = min(min(tower, nacelle), base);
            // A third of the turn, over and over.
            let third = 2.0943951;
            let angle = atan2(hub.x, hub.y) + s.b.z * (0.7 + 0.2 * h.x) + 6.0 * h.y;
            let near = (fract(angle / third + 0.5) - 0.5) * third;
            let r = length(hub);
            let blade = max(abs(sin(near)) * r - 0.017 * (1.15 - r / 0.36), max(r - 0.36, -cos(near)));
            dist = min(dist, blade);
            // Never thinner than it takes to be seen.
            let shown = cover(dist - 0.35 * w, w);
            if (shown > 0.02) {
                let white = mix(vec3<f32>(0.90, 0.91, 0.92), vec3<f32>(0.85, 0.62, 0.12), step(base, 0.0));
                // Against the light sky they stand dark, white as they are.
                let far = mix(0.6 * haze, 1.0, 0.3 * (1.0 - f));
                let was = select(u.horizon.rgb, colour, top > e);
                colour = mix(was, mix(white * (shade * 0.42 + lit * 0.12 * front), u.horizon.rgb, far), shown);
                top = max(top, e + pixel);
            }
            let l = length(hub - vec2<f32>(0.0, 0.03)) / w;
            lamps += vec3<f32>(1.0, 0.12, 0.06) * exp(-l * l * 0.5) * smoothstep(-0.2, 0.6, sin(s.b.z * 2.0)) * (0.5 + 0.5 * f) * night;
        }
        return vec4<f32>(select(vec3<f32>(0.0), colour, top > 0.0) + lamps, step(1e-5, top));
    } else if (kind == 12) {
        // A castle on its headland, half a ruin: a keep, a round tower with
        // its roof still on, a broken wall between, on a knoll of the rock
        // that shows through the turf below and breaks off to the sea.
        let way = select(-1.0, 1.0, fract(n * 3.3) > 0.5);
        let q = x * way;
        let r = o / (0.26 * tall);
        let jag = grit(vec2<f32>(r * 1.3, 5.0 * n)) - 0.5 + 0.22 * (grit(vec2<f32>(r * 3.1, 9.0 * n)) - 0.5);
        let unit = 0.50 * tall;
        let m = vec2<f32>((o * way - 0.10 * s.a.y) / unit, (e - 0.43 * tall) / unit);
        // Long and easy up from the land, a knoll, then down in steps.
        let climb = 0.12 + 0.24 * smoothstep(-1.0, 0.0, q) + 0.10 * exp(-pow((m.x - 0.2) * 0.75, 2.0));
        let fall = smoothstep(0.66, 0.40, q + 0.09 * jag) * 0.86 + 0.14 * smoothstep(0.95, 0.70, q + 0.1 * jag);
        let hill = tall * (climb + 0.055 * jag) * fall * smoothstep(1.0, 0.80, abs(x));
        let far = 0.42 * tall * hinterland(o, n) * smoothstep(0.7, -0.1, q) * smoothstep(1.0, 0.75, abs(x));
        top = max(hill, far);
        let p = vec2<f32>(o, e) / (0.26 * tall) + 40.0 * n;
        let face = rock(p, pixel / (0.26 * tall), side, front);
        let under = (hill - e) / tall;
        // Cliff to seaward and along the foot; turf above, worn through.
        let steep = smoothstep(0.26, 0.44, q + 0.10 * jag);
        let sheer = clamp(smoothstep(0.16, 0.02, e / tall - 0.10 * grit(p * 1.1) - 0.04) + steep * smoothstep(0.02, 0.07, under) + smoothstep(0.62, 0.74, grit(p * vec2<f32>(0.5, 0.9) + 3.0)), 0.0, 1.0);
        let turf = mix(vec3<f32>(0.19, 0.26, 0.10), vec3<f32>(0.36, 0.35, 0.17), grit(p * vec2<f32>(0.5, 1.4) + 8.0)) * (0.85 + 0.3 * grit(p * 5.0));
        let sward = clamp(0.42 + 0.35 * front + 1.1 * (grit(vec2<f32>(r * 0.55 + 0.4 * side, e / tall * 2.0)) - grit(vec2<f32>(r * 0.55, e / tall * 2.0))), 0.12, 1.0);
        var stone_ = mix(vec3<f32>(0.27, 0.25, 0.23), vec3<f32>(0.48, 0.44, 0.38), grit(p * 1.9)) * (0.45 + 0.55 * face.y);
        stone_ = mix(stone_, turf, 0.6 * face.z);
        stone_ *= 0.45 + 0.55 * smoothstep(0.02, 0.08, e / tall);
        colour = mix(turf * (shade * 0.6 + lit * 0.75 * sward), stone_ * (1.0 + 0.5 * rubble(vec2<f32>(o, e) / pixel, 1.7, side)) * (shade * 0.62 + lit * 0.85 * face.x), sheer);
        if (e > hill) {
            colour = vec3<f32>(0.23, 0.29, 0.18) * (shade * 0.6 + lit * 0.42);
            haze = mix(haze, 1.0, 0.55);
        }
        let surf = smoothstep(0.45, 0.8, grit(vec2<f32>(r * 3.0 + 0.05 * s.b.z, 1.0))) * smoothstep(2.6 * pixel, 0.8 * pixel, e);
        colour = mix(colour, shade * 0.4 + lit * 0.6, 0.7 * surf);
        // In its own heights, from the crown of the headland.
        let w = pixel / unit;
        let teeth = 0.045 * step(0.5, fract(m.x / 0.09));
        let gone = 0.16 * smoothstep(-0.02, 0.08, m.x) * grit(vec2<f32>(m.x * 26.0, 2.0));
        let keep = max(abs(m.x + 0.12) - 0.20, max(-m.y - 0.3, m.y - 0.70 - teeth * step(m.x, 0.0) + gone));
        let turret = max(abs(m.x + 0.29) - 0.055, max(-m.y - 0.3, m.y - 0.84 - teeth));
        let round_ = max(abs(m.x - 0.62) - 0.115, max(-m.y - 0.3, m.y - 0.60));
        let roof = max(abs(m.x - 0.62) - 0.155 * (0.98 - m.y) / 0.38, max(0.60 - m.y, m.y - 0.98));
        let broken = 0.27 + 0.16 * (grit(vec2<f32>(m.x * 7.0, 3.0)) - 0.5) + 0.07 * (grit(vec2<f32>(m.x * 23.0, 5.0)) - 0.5) - 0.24 * smoothstep(-0.35, -0.98, m.x);
        let wall = max(abs(m.x + 0.12) - 0.86, max(-m.y - 0.3, m.y - broken - teeth * step(0.0, m.x)));
        let stone = min(min(keep, turret), min(round_, wall));
        // The crown of the hill in front of its foot.
        let shown = cover(min(stone, roof), w) * smoothstep(-2.0, 1.2, (e - hill) / pixel + 2.0 - 3.2 * grit(vec2<f32>(m.x * 17.0, 7.0)));
        if (shown > 0.05) {
            // Their round sides turn from the light; the keep's one face.
            let turn = select(0.0, (m.x - 0.62) / 0.115, round_ <= stone || roof < stone) * way * side;
            let course = (0.72 + 0.40 * grit(m * vec2<f32>(9.0, 13.0)) + 0.16 * grit(m * vec2<f32>(30.0, 44.0))) * mix(0.74, 1.0, smoothstep(-0.05, 0.22, (e - hill) / unit));
            var body = select(vec3<f32>(0.50, 0.46, 0.40), vec3<f32>(0.30, 0.20, 0.17), roof < stone) * course;
            body *= select(1.0, 0.8, wall <= stone);
            haze = between;
            let slit = max(abs(abs(m.x + 0.12) - 0.09) - 0.014, abs(fract(m.y / 0.24) - 0.5) * 0.24 - 0.035);
            body *= 1.0 - 0.6 * cover(slit, w) * step(keep, 0.0) * step(m.y, 0.62);
            colour = mix(select(colour, u.horizon.rgb, e > top), body * (shade * 0.6 + lit * clamp(0.42 + 0.3 * front + 0.35 * turn, 0.1, 1.0)), shown);
            top = max(top, select(0.0, e + pixel, shown > 0.3));
        }
        // Someone is in: a light in the keep, one up the tower.
        let a = length(m - vec2<f32>(-0.03, 0.36)) / w;
        let b = length(m - vec2<f32>(0.62, 0.42)) / w;
        lamps = vec3<f32>(1.0, 0.66, 0.30) * (exp(-a * a * 0.4) + 0.8 * exp(-b * b * 0.4)) * night;
    } else {
        // A low shore: dunes, a line of trees, a village and its church,
        // windmills turning.
        let ends = smoothstep(1.0, 0.7, abs(x));
        let dune = tall * (0.16 + 0.16 * wave_tile(vec2<f32>(o * 3.0, n + 0.2)).w) * ends;
        let wood = tall * 0.2 * smoothstep(0.42, 0.6, broad.w) * (0.6 + 0.6 * wave_tile(vec2<f32>(o * 16.0, n)).w) * ends;
        top = dune + wood;
        let sand = vec3<f32>(0.76, 0.68, 0.5) * (shade * 0.6 + lit * (0.3 + 0.35 * front));
        let green = vec3<f32>(0.2, 0.26, 0.14) * (shade * 0.6 + lit * (0.3 + 0.35 * front));
        colour = mix(sand, green, smoothstep(0.55, 0.9, e / max(dune, 1e-4) + 0.3 * (rough.w - 0.5)));
        // The mills, one in each stretch of shore that has one.
        let stretch = 0.16;
        let c = floor(o / stretch);
        let h = hash22(vec2<f32>(c, floor(n * 100.0)));
        let m = vec2<f32>(o - (c + 0.15 + 0.7 * h.x) * stretch, e - dune * 0.8) / (0.62 * tall);
        let w = pixel / (0.62 * tall);
        if (abs(m.x) < 0.75 && h.y > 0.45 && ends > 0.6) {
            let hub = m - vec2<f32>(0.0, 0.72);
            let tower = max(abs(m.x) - 0.17 + 0.09 * m.y, max(m.y - 0.8, -m.y));
            let turned = rotate(hub, s.b.z * (0.5 + 0.3 * h.x) + h.x * 6.0);
            let arm = abs(turned);
            let sail = max(min(arm.x, arm.y) - 0.045, max(arm.x, arm.y) - 0.6);
            let shown = cover(min(tower, sail), w);
            if (shown > 0.05) {
                colour = mix(select(colour, u.horizon.rgb, e > top), vec3<f32>(0.3, 0.24, 0.2) * (shade * 0.6 + lit * 0.4), shown);
                top = max(top, e + pixel);
            }
            let lamp = length(m - vec2<f32>(0.0, 0.3)) / w;
            lamps = vec3<f32>(1.0, 0.72, 0.36) * exp(-lamp * lamp * 0.6) * night;
        }
        // The church.
        let q = vec2<f32>(o + 0.2 * s.a.y, e - dune * 0.8) / tall;
        let spire = max(abs(q.x) - 0.062 * clamp((0.78 - q.y) * 3.2, 0.0, 1.0), max(-q.y, q.y - 0.78));
        let nave = max(abs(q.x - 0.14) - 0.13, q.y - 0.3 + 0.5 * max(abs(q.x - 0.14) - 0.06, 0.0));
        let church = cover(min(spire, nave), pixel / tall);
        if (church > 0.05) {
            colour = mix(select(colour, u.horizon.rgb, e > top), vec3<f32>(0.32, 0.27, 0.25) * (shade * 0.6 + lit * 0.4), church);
            top = max(top, e + pixel);
        }
        let g = o / 0.006;
        let k = hash22(vec2<f32>(floor(g), 5.0 + floor(n * 100.0)));
        let at = vec2<f32>(fract(g) - 0.5, (e - pixel * (1.5 + 3.0 * k.y)) / 0.006);
        lamps += vec3<f32>(1.0, 0.72, 0.38) * exp(-dot(at, at) * 10.0) * 0.7 * step(0.82, k.x) * night * ends;
    }
    let shown = smoothstep(top + 0.7 * pixel, top - 0.7 * pixel, e) * step(1e-5, top);
    // Surf along its foot; and the haze, thicker low down.
    colour = mix(colour, lit * 0.7, 0.35 * smoothstep(1.6 * pixel, 0.3 * pixel, e));
    haze = clamp(haze + 0.16 * exp(-e / (0.3 * tall)), 0.0, 1.0);
    return vec4<f32>(mix(colour, u.horizon.rgb, haze) * shown + lamps * (1.0 - 0.5 * haze), shown);
}

// It is drawn ahead with the heavens, a slice a frame, into the rows below
// them: so its light follows the sky's, and the view only reads it. Each
// kind has a pipeline of its own, with nothing of the others in it.
fn coast_ahead(in: Varying, kind: i32) -> vec4<f32> {
    let s = u.shapes[u32(u.strip.w)];
    let row = in.position.y - STRIP_ROWS;
    let band = floor(row / BAND_ROWS);
    let long = 2.0 * BAKE_SIZE.x - BAND_SHARED;
    let along = (in.position.x + u.scene_look.x + band * (BAKE_SIZE.x - BAND_SHARED)) / long - 0.5;
    let up = 1.0 - (row - band * BAND_ROWS) / BAND_ROWS;
    if (kind >= 13) {
        return terrain(s, kind, s.c.z + along * s.c.w, up * s.a.w);
    }
    return coast(s, kind, s.c.z + along * s.c.w, up * s.a.w);
}

@fragment
fn fs_cliffs(in: Varying) -> @location(0) vec4<f32> {
    return coast_ahead(in, 0);
}

@fragment
fn fs_port(in: Varying) -> @location(0) vec4<f32> {
    return coast_ahead(in, 1);
}

@fragment
fn fs_mountains(in: Varying) -> @location(0) vec4<f32> {
    return coast_ahead(in, 2);
}

@fragment
fn fs_islands(in: Varying) -> @location(0) vec4<f32> {
    return coast_ahead(in, 3);
}

@fragment
fn fs_lowland(in: Varying) -> @location(0) vec4<f32> {
    return coast_ahead(in, 4);
}

@fragment
fn fs_fjord(in: Varying) -> @location(0) vec4<f32> {
    return coast_ahead(in, 5);
}

@fragment
fn fs_glacier(in: Varying) -> @location(0) vec4<f32> {
    return coast_ahead(in, 6);
}

@fragment
fn fs_stacks(in: Varying) -> @location(0) vec4<f32> {
    return coast_ahead(in, 7);
}

@fragment
fn fs_palms(in: Varying) -> @location(0) vec4<f32> {
    return coast_ahead(in, 8);
}

@fragment
fn fs_desert(in: Varying) -> @location(0) vec4<f32> {
    return coast_ahead(in, 9);
}

@fragment
fn fs_village(in: Varying) -> @location(0) vec4<f32> {
    return coast_ahead(in, 10);
}

@fragment
fn fs_turbines(in: Varying) -> @location(0) vec4<f32> {
    return coast_ahead(in, 11);
}

@fragment
fn fs_castle(in: Varying) -> @location(0) vec4<f32> {
    return coast_ahead(in, 12);
}

@fragment
fn fs_peaks(in: Varying) -> @location(0) vec4<f32> {
    return coast_ahead(in, 13);
}

@fragment
fn fs_volcanic(in: Varying) -> @location(0) vec4<f32> {
    return coast_ahead(in, 14);
}

@fragment
fn fs_karst(in: Varying) -> @location(0) vec4<f32> {
    return coast_ahead(in, 15);
}

@fragment
fn fs_mesas(in: Varying) -> @location(0) vec4<f32> {
    return coast_ahead(in, 16);
}

// The coast at a pixel, or its image in the sea: broken into bands and drawn
// out by the swell; the rougher the sea, the less of it.
@fragment
fn fs_sight_coast(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let d = ray(spot(in.position.xy));
    var o = bearing(d) - s.a.x;
    var e = d.y;
    var much = s.c.x;
    var water = 0.0;
    if (d.y < 0.0) {
        let t = wave_tile(vec2<f32>(o * 6.0, d.y * 120.0) + u.wave_shift.zw);
        let tilt = t.xy * (0.02 + u.waves.y) * vec2<f32>(0.3, 0.6);
        o += tilt.x;
        e = max(-d.y * 0.75 + tilt.y, 0.0);
        much *= mix(0.6, 0.12, smoothstep(0.02, 0.25, u.waves.y)) * (0.5 + 0.8 * t.w) * smoothstep(s.c.y, 0.4 * s.c.y, -d.y / s.a.z);
        water = 0.25;
    }
    let long = 2.0 * BAKE_SIZE.x - BAND_SHARED;
    let along = clamp(((o - s.c.z) / s.c.w + 0.5) * long, 0.5, long - 0.5);
    let down = (1.0 - e / s.a.w) * BAND_ROWS;
    if (abs(o) > s.a.y || down < 0.0) {
        return vec4<f32>(0.0);
    }
    let band = step(0.5 * long, along);
    let at = vec2<f32>(along - band * (BAKE_SIZE.x - BAND_SHARED), STRIP_ROWS + band * BAND_ROWS + clamp(down, 0.5, BAND_ROWS - 0.5));
    let shape = textureSampleLevel(heavens, baked_sampler, at / vec2<f32>(BAKE_SIZE.x, HEAVENS_ROWS), 0.0);
    return vec4<f32>(mix(shape.rgb, u.water.rgb * shape.a, water), shape.a) * much;
}

// A bird (`b`: its heading, radians from the right towards straight out, its
// climb, how far it leans, half its span in metres; `c`: how far up its arms
// and its hands are, how far folded back, its species): its body from tail
// to bill, and its two wings, each an arm and a hand, as they are seen from
// the eye. All but the pixel's place is worked out once a corner.
struct BirdVarying {
    @builtin(position) position: vec4<f32>,
    // The pixel, in metres from it.
    @location(0) @interpolate(linear) at: vec2<f32>,
    // From tail to bill; the wing beyond it and the one before it, from
    // wrist to tip.
    @location(1) @interpolate(flat) body: vec4<f32>,
    @location(2) @interpolate(flat) far: vec4<f32>,
    @location(3) @interpolate(flat) near: vec4<f32>,
    // Half as wide as the far wing's arm and hand are seen, and the near's.
    @location(4) @interpolate(flat) wide: vec4<f32>,
    // The far wing's and the near one's light; the body's, half its width.
    @location(5) @interpolate(flat) light: vec4<f32>,
    // The shoulder; how dark the wings' tips are; the haze.
    @location(6) @interpolate(flat) look: vec4<f32>,
    // A pixel, metres there.
    @location(7) @interpolate(flat) scale: f32,
};

// How broad its wings are, how dark their tips, how light its back and wings
// are above, and below: a gull, an albatross, a gannet, a storm petrel, a
// puffin. And its tail and its bill behind and before its middle, and half
// its body's width, for half its span.
const PLUMAGE = array<vec4<f32>, 5>(
    vec4<f32>(1.0, 0.85, 0.72, 0.95),
    vec4<f32>(0.62, 0.9, 0.30, 0.95),
    vec4<f32>(0.75, 1.0, 1.0, 0.95),
    vec4<f32>(1.2, 0.5, 0.14, 0.10),
    vec4<f32>(1.25, 0.3, 0.12, 0.25),
);
const BUILD = array<vec3<f32>, 5>(
    vec3<f32>(-0.44, 0.42, 0.085),
    vec3<f32>(-0.32, 0.36, 0.060),
    vec3<f32>(-0.46, 0.52, 0.080),
    vec3<f32>(-0.42, 0.34, 0.090),
    vec3<f32>(-0.42, 0.50, 0.170),
);

@vertex
fn vs_bird(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> BirdVarying {
    let s = u.shapes[i];
    let species = u32(s.c.w + 0.5);
    let plumage = PLUMAGE[species];
    let build = BUILD[species];
    let half = s.b.w;
    // Ahead of it, its right-hand side as it heads to the right, and up from
    // its back: headed, climbing and leaning.
    let ahead = vec3<f32>(cos(s.b.y) * cos(s.b.x), sin(s.b.y), cos(s.b.y) * sin(s.b.x));
    let flat_ = vec3<f32>(-sin(s.b.x), 0.0, cos(s.b.x));
    let over = cross(flat_, ahead);
    let side = flat_ * cos(s.b.z) - over * sin(s.b.z);
    let back = over * cos(s.b.z) + flat_ * sin(s.b.z);
    // The way it is seen, and across and up that.
    let eye = ray(unlevel(s.a.xy));
    let right = normalize(vec3<f32>(eye.z, 0.0, -eye.x));
    let seen_ = mat2x3<f32>(right, cross(eye, right));
    let shoulder = ahead * (0.10 * half);
    let fold = s.c.z;
    let flat_ahead = ahead * seen_;
    var out: BirdVarying;
    var wide: array<vec2<f32>, 2>;
    var light: array<f32, 2>;
    var wing: array<vec4<f32>, 2>;
    // The wing on the far side first.
    let far_side = select(-1.0, 1.0, dot(side, eye) > 0.0);
    for (var k = 0; k < 2; k++) {
        let hand = select(-far_side, far_side, k == 0);
        let arm_way = side * hand * cos(s.c.x) + back * sin(s.c.x);
        let hand_way = side * hand * cos(s.c.y) + back * sin(s.c.y);
        let wrist = shoulder + (arm_way * (0.42 - 0.24 * fold) + ahead * (0.09 + 0.04 * fold)) * half;
        let tip = wrist + (hand_way * (0.58 - 0.50 * fold) - ahead * (0.17 + 0.62 * fold)) * half;
        let a = (wrist - shoulder) * seen_;
        let b = (tip - wrist) * seen_;
        wing[k] = vec4<f32>(wrist * seen_, tip * seen_);
        // As much of their breadth as is turned to the eye.
        let across = abs(vec2<f32>(
            a.x * flat_ahead.y - a.y * flat_ahead.x,
            b.x * flat_ahead.y - b.y * flat_ahead.x,
        )) / max(vec2<f32>(length(a), length(b)), vec2<f32>(1e-3));
        wide[k] = (vec2<f32>(0.135, 0.105) * across * plumage.x * (1.0 - 0.4 * fold) + 0.012) * half;
        let top = back * cos(s.c.x) - side * hand * sin(s.c.x);
        let below = dot(top, eye) > 0.0;
        let turned = 0.55 + 0.45 * clamp(dot(top, u.light.xyz) * 1.4, -0.6, 1.0);
        light[k] = select(plumage.z * turned, plumage.w * (0.62 - 0.22 * turned), below);
    }
    out.far = wing[0];
    out.near = wing[1];
    out.wide = vec4<f32>(wide[0], wide[1]);
    out.body = vec4<f32>(ahead * (build.x * half) * seen_, ahead * (build.y * half) * seen_);
    out.light = vec4<f32>(light[0], light[1], mix(plumage.z, plumage.w, 0.75) * 0.72, build.z * half);
    out.look = vec4<f32>(shoulder * seen_, plumage.y, s.a.w);
    let corner = mix(s.area.xy, s.area.zw, quad_corner(v));
    out.scale = u.frame.w / s.a.z;
    out.at = (level(corner) - s.a.xy) / s.a.z;
    out.position = vec4<f32>(corner * u.frame.z / u.frame.x, 0.0, 1.0);
    return out;
}

// How far `p` is off the line from `a` to `b`, and how far along it.
fn off_bone(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    let way_ = b - a;
    let along = clamp(dot(p - a, way_) / max(dot(way_, way_), 1e-6), 0.0, 1.0);
    return vec2<f32>(length(p - a - way_ * along), along);
}

// A wing's cover and its light at `p`: broad at the arm, its hand tapering
// to a dark tip.
fn wing_at(p: vec2<f32>, shoulder: vec2<f32>, wing: vec4<f32>, wide: vec2<f32>, light: f32, tip: f32, w: f32) -> vec2<f32> {
    let arm = off_bone(p, shoulder, wing.xy);
    let hand = off_bone(p, wing.xy, wing.zw);
    let taper = wide.y * (1.0 - 0.85 * hand.y * hand.y);
    let dist = min(arm.x - mix(wide.x, wide.y, arm.y), hand.x - taper);
    return vec2<f32>(cover(dist, w), light * (1.0 - tip * smoothstep(0.55, 0.8, hand.y)));
}

@fragment
fn fs_sight_bird(in: BirdVarying) -> @location(0) vec4<f32> {
    let p = in.at;
    let w = in.scale;
    let far = wing_at(p, in.look.xy, in.far, in.wide.xy, in.light.x, in.look.z, w);
    let near = wing_at(p, in.look.xy, in.near, in.wide.zw, in.light.y, in.look.z, w);
    // Its body: deep at the breast, a narrow tail, a small head and a bill.
    let spine = off_bone(p, in.body.xy, in.body.zw);
    let b = (spine.y - 0.60) / select(0.62, 0.42, spine.y > 0.60);
    let body = cover(spine.x - in.light.w * (0.10 + 0.90 * (1.0 - b * b)), w);
    let alpha = max(max(far.x, near.x), body);
    let light = mix(mix(far.y, in.light.z, body), near.y, near.x);
    let colour = mix(u.cloud_shade.rgb * 0.2, mix(u.cloud_shade.rgb, u.cloud_lit.rgb, 0.8), light);
    return paint(colour, alpha, in.look.w);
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
    let f = spot(in.position.xy);
    let p = level(f);
    let head = s.a.xy;
    let tail = s.a.zw;
    let near = segment(p, tail, head);
    let off = near.x / s.b.x;
    let light = exp(-off * off) * near.y * near.y * s.b.y * (1.0 - s.b.z);
    let r = length(p - head) / (s.b.x * 1.3);
    return vec4<f32>(s.c.rgb * (light + exp(-r * r) * s.b.y * (1.0 - s.b.z)) * beyond(ray(f)), 0.0);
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
    let p = level(spot(in.position.xy));
    let base = s.a.xy;
    let top = s.a.zw;
    let spread = length(top - base);
    // The clouds over the horizon lit from inside: wide and low, cut off
    // by the sea.
    let r = (p - top) / vec2<f32>(spread * 2.0, spread * 0.7);
    let cloud = wave_tile(p / spread * vec2<f32>(0.25, 0.6) + s.b.x).w;
    let glow = exp(-dot(r, r)) * s.b.y * (0.3 + cloud) * smoothstep(base.y, base.y + spread * 0.1, p.y);
    var near = 1e3;
    var forks = 1e3;
    var last = top;
    // Only where it strikes, and while it does.
    let strikes = s.b.z > 0.0 && p.y < top.y + 0.1 * spread && p.y > base.y - 0.1 * spread
        && abs(p.x - mix(base.x, top.x, clamp((p.y - base.y) / (top.y - base.y), 0.0, 1.0))) < 0.6 * spread;
    for (var k = 1; k <= 7 && strikes; k++) {
        let f = f32(k) / 7.0;
        let jitter = (hash21(vec2<f32>(f32(k), s.b.x)) - 0.5) * spread * 0.35 * (1.0 - abs(f - 0.5));
        let to = mix(top, base, f) + vec2<f32>(select(jitter, 0.0, k == 7), 0.0);
        near = min(near, segment(p, last, to).x);
        last = to;
        // Half its bends fork, away from it and down.
        let h = hash22(vec2<f32>(f32(k) + 9.0, s.b.x));
        if (k < 6 && h.x < 0.55) {
            let aside = select(-1.0, 1.0, h.y > 0.5) * spread;
            let knee = to + vec2<f32>(aside * 0.12, -0.07 * spread);
            let tip = knee + vec2<f32>(aside * (0.04 + 0.16 * h.x), -0.16 * spread);
            let end = vec2<f32>(tip.x, max(tip.y, base.y));
            forks = min(forks, min(segment(p, to, knee).x, segment(p, vec2<f32>(knee.x, max(knee.y, base.y)), end).x));
        }
    }
    let n = near / s.b.w;
    let m = forks / s.b.w;
    let bolt = max(exp(-n * n), 0.5 * exp(-m * m)) * s.b.z;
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
    // Nothing of it under the water, ahead of its nose, or past its flukes.
    if (q.y < -w || along < -0.05 || along > 1.3) {
        return vec4<f32>(0.0);
    }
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
    // Snow lying in drifts on it, over an edge the sea has gnawed at.
    let top = 0.46 + 0.10 * sin(q.x * 0.9 + s.b.w) + 0.04 * sin(q.x * 2.7 + 2.0 * s.b.w);
    let bitten = noise(vec2<f32>(q.x * 1.6 + s.b.w, q.y * 3.0));
    let end = half * 0.94 + (bitten - 0.5) * 0.7 - 0.5 * max(q.y, 0.0);
    let floe = max(abs(q.x) - end, max(-q.y - 0.1, q.y - top));
    var alpha = cover(floe, w);
    // White on top, blue in the shade under its lip, green at the water.
    let face = smoothstep(top - 0.20, top - 0.12, q.y + (bitten - 0.5) * 0.12);
    let ice = mix(vec3<f32>(0.26, 0.50, 0.54), vec3<f32>(0.52, 0.72, 0.82), smoothstep(0.0, 0.35, q.y));
    var colour = mix(ice * (0.8 + 0.35 * bitten) * u.cloud_lit.rgb, u.cloud_lit.rgb * (0.94 + 0.14 * bitten), face);
    for (var j = 0; j < 5; j++) {
        let h = hash22(vec2<f32>(f32(j), s.b.w));
        var x = (h.x - 0.5) * 1.5 * half;
        var y = top - 0.03;
        if (j == 0 && s.b.z >= 0.0) {
            // The one going in: along to the edge and down.
            x = mix(x, half + 0.8, min(s.b.z * 1.4, 1.0));
            y -= max(s.b.z - 0.7, 0.0) * 3.0;
        }
        var figure: f32;
        var dark = u.cloud_shade.rgb * 0.2;
        if (s.b.y < 0.5) {
            // A seal on its belly: thick at the chest and thin to the tail,
            // its flippers up behind, its head raised or laid down.
            let faces = select(-1.0, 1.0, h.y > 0.5);
            let p = vec2<f32>((q.x - x) * faces, q.y - y);
            let along = clamp((p.x + 0.85) / 1.55, 0.0, 1.0);
            let thick = 0.05 + 0.20 * smoothstep(0.0, 0.65, along) * (1.0 - 0.35 * smoothstep(0.75, 1.0, along));
            let body = length(vec2<f32>(p.x - clamp(p.x, -0.85, 0.62), p.y - thick)) - thick;
            let lifts = 0.24 * fract(h.y * 7.0);
            let head = length((p - vec2<f32>(0.86, 0.22 + lifts)) * vec2<f32>(0.8, 1.0)) - 0.115;
            let neck = segment(p, vec2<f32>(0.55, 0.22), vec2<f32>(0.84, 0.21 + lifts)).x - 0.12;
            let tail = segment(p, vec2<f32>(-0.82, 0.06), vec2<f32>(-1.08, 0.17)).x - 0.045;
            figure = min(min(body, head), min(neck, tail));
            // Lit on the back, paler and mottled on the belly.
            let coat = mix(vec3<f32>(0.20, 0.19, 0.18), vec3<f32>(0.40, 0.37, 0.33), h.x);
            let back = smoothstep(0.05, 0.42, p.y);
            dark = coat * mix(u.cloud_shade.rgb * 0.9, u.cloud_lit.rgb * 1.1, back);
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
    let d = ray(spot(in.position.xy));
    let angle = acos(clamp(dot(d, s.a.xyz), -1.0, 1.0));
    let out = angle - 0.384;
    let hue = mix(vec3<f32>(1.0, 0.45, 0.25), vec3<f32>(0.85, 0.92, 1.0), clamp(out / 0.03 + 0.3, 0.0, 1.0));
    let ring = exp(-out * out / 0.0002) * 0.1 + smoothstep(0.0, 0.08, out) * exp(-out / 0.1) * 0.04;
    let height = (d.y - s.a.y) / 0.012;
    let dog = exp(-height * height) * (exp(-max(out, 0.0) / 0.04) * smoothstep(-0.012, 0.0, out)) * 0.6;
    // Faded out short of the quad, which ends 0.48 off the sun.
    let low = smoothstep(-0.01, 0.03, d.y) * smoothstep(0.09, 0.05, out);
    return vec4<f32>(hue * (ring + dog) * u.cloud_lit.rgb * s.a.w * low * beyond(d), 0.0);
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
    let width = h * (0.016 + 0.03 * y + 0.13 * pow(max(y, 0.0), 5.0));
    let swirl = wave_tile(vec2<f32>(x / width * 0.2, y * 3.0 - s.b.z * 0.3) + s.b.w).w;
    let lowered = smoothstep(1.0 - s.b.y - 0.05, 1.0 - s.b.y, y) * step(y, 1.0);
    // Its edges fray the higher up, and it goes into the cloud, not up to it.
    let ragged = w + 0.55 * width * smoothstep(0.1, 0.8, y);
    let funnel = smoothstep(ragged, -ragged, abs(x) - width * (0.75 + 0.5 * swirl)) * lowered
        * (0.6 + 0.35 * swirl) * smoothstep(0.98, 0.55, y);
    let touch = smoothstep(0.9, 1.0, s.b.y);
    let foot = length(vec2<f32>(q.x / (h * 0.07), q.y / (h * 0.035)));
    let churn = wave_tile(q / h * 4.0 + vec2<f32>(s.b.z * 0.1, s.b.w)).w;
    let spray = smoothstep(1.0, 0.3, foot) * touch * (0.3 + 0.5 * churn) * step(0.0, q.y);
    let colour = mix(u.cloud_shade.rgb * (0.45 + 0.3 * swirl), mix(u.horizon.rgb, u.cloud_lit.rgb, 0.5), spray / max(funnel + spray, 1e-3));
    return paint(colour, max(funnel, spray), s.a.w);
}

// The green flash (`b`: how strong): the last sliver of the setting sun,
// or the first of the rising, turned green for a second.
@fragment
fn fs_sight_flash(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let d = ray(spot(in.position.xy));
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
    let q = (level(spot(in.position.xy)) - s.a.xy) / r0;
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
    let clear = beyond(ray(spot(in.position.xy)));
    return vec4<f32>(light * (1.0 - hides * 0.99) + u.zenith.rgb * 0.12 * hides, hides) * clear;
}

// A great comet (`a`: its head on the level glass and which way its tails
// go; `b`: how long they are, a seed). It adds light, covering nothing.
@fragment
fn fs_sight_comet(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let p = level(spot(in.position.xy)) - s.a.xy;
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
    return vec4<f32>(light * shown * s.b.z * sky * beyond(ray(spot(in.position.xy))), 0.0);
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
    let d = ray(spot(in.position.xy));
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
// height, on the level glass, how strong; `b`: a seed, seconds, its lower
// edge): light in the haze under the cloud, where the cloud they come through
// is thin, no two as bright or as long, and faint; and where they come down,
// the sea shining.
@fragment
fn fs_sight_beams(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let f = spot(in.position.xy);
    let p = level(f);
    let down = max(s.a.y - p.y, 0.05);
    // Where the shaft through here is bound.
    let slope = (p.x - s.a.x) / down;
    let t = s.b.y;
    // The cloud it came through, a third of the way down from the rift.
    let from_ = vec2<f32>(s.a.x + slope * 0.36, s.a.y - 0.36);
    let cloud = textureSampleLevel(heavens, baked_sampler, in_heavens(ray(unlevel(from_))), 0.0).rgb;
    let lit = max(dot(u.cloud_lit.rgb, vec3<f32>(0.333)), 1e-4);
    let gap = smoothstep(0.42, 0.86, dot(cloud, vec3<f32>(0.333)) / lit);
    let broad = wave_tile(vec2<f32>(slope * 0.80 + t * 0.0022, 0.31 + t * 0.0014) + s.b.x).w;
    let fine = wave_tile(vec2<f32>(slope * 2.30 - t * 0.0034, 0.77 + t * 0.0010) + s.b.x).w;
    let shaft = smoothstep(0.24, 0.62, broad * 0.68 + fine * 0.32) * (0.45 + 0.55 * gap);
    let spread = exp(-slope * slope * 0.9);
    // The haze's own colour, warmed.
    let gold = mix(u.horizon.rgb, u.cloud_lit.rgb * vec3<f32>(1.10, 0.98, 0.80), 0.7);
    let over = p.y - s.a.z;
    if (over >= 0.0) {
        // Out of the cloud's base, fading through the air below; each gives
        // out at its own height.
        let h = over / max(s.a.y - s.a.z, 0.1);
        let base = smoothstep(0.98, 0.50, h);
        let gives = mix(1.0, smoothstep(0.0, 0.45, h), 0.75 * fine);
        let light = spread * shaft * base * gives * (0.62 + 1.05 * h);
        // The bright cloud they break from.
        let glow = 0.45 * spread * gap * smoothstep(0.42, 0.95, h);
        return vec4<f32>(gold * (light + glow) * s.a.w, 0.10 * (1.0 - shaft) * base * s.a.w);
    }
    // The light lying on the sea: pools of it far off, breaking into sparkle
    // nearer.
    let sparkle = glimmer(f).z;
    let ends = smoothstep(0.0, 0.16, f.y - s.b.z);
    let pool = exp(over * 13.0) * (0.20 + 0.60 * sparkle) + sparkle * sparkle * exp(over * 4.0) * 0.9;
    return vec4<f32>(gold * spread * shaft * pool * ends * s.a.w, 0.0);
}

// A volcano in eruption on the horizon (`a`: its bearing, half its width in
// radians, its height as the sine of an elevation, seconds; `b`: a seed, how
// long since it last burst out, seconds, and how hard),
// in four shapes, none larger than what it shows: the glow in the air, the
// ash and the fire thrown up, the mountain, and its light in the sea.
struct Eruption {
    // From the crater, radians and the sine of an elevation.
    vent: vec2<f32>,
    e: f32,
    beat: f32,
};

// How long since it last burst out, and how hard.
fn burst(s: Shape) -> vec2<f32> {
    return s.b.yz;
}

fn eruption(in: SightVarying, s: Shape) -> Eruption {
    let d = ray(spot(in.position.xy));
    let b = burst(s);
    // It smoulders, and flares up with each burst.
    let beat = 0.42 + 0.06 * sin(s.a.w * 1.9) + 0.75 * b.y * smoothstep(0.0, 0.18, b.x) * exp(-b.x * 0.85);
    return Eruption(vec2<f32>(bearing(d) - s.a.x, d.y - s.a.z * 0.84), d.y, beat);
}

// How bright what glows is, `heat` 0..1: dull red, orange, yellow.
fn molten(heat: f32) -> vec3<f32> {
    return vec3<f32>(1.0, 0.20, 0.03) * heat * 1.5 + vec3<f32>(1.0, 0.62, 0.20) * heat * heat * heat * 1.9;
}

@fragment
fn fs_sight_glow(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let v = eruption(in, s);
    let off = length(v.vent * vec2<f32>(1.0, 0.8));
    let glow = exp(-off * 15.0) * 0.45 * v.beat * smoothstep(0.3, 0.17, off) * smoothstep(-0.002, 0.002, v.e);
    return vec4<f32>(vec3<f32>(1.0, 0.26, 0.06) * glow, 0.0);
}

// The ash: a column off the crater, spreading and leaning downwind, each
// burst another heap of it, lit red from below where its billows turn down to
// the fire; and the jet of each burst.
@fragment
fn fs_sight_ash(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let v = eruption(in, s);
    let vent = v.vent;
    let t = s.a.w;
    let b = burst(s);
    let up = max(vent.y, 0.0);
    let lean = vent.x - up * up * 1.1 - up * 0.10;
    // Nothing of it out here.
    if (vent.y < -0.02 || up > 0.42 || abs(lean) > 0.040 + 0.62 * up + 0.010 * b.x) {
        return vec4<f32>(0.0);
    }
    // It climbs in heaps, some thicker, some nearly parted.
    let heap = grit(vec2<f32>(up * 16.0 - t * 0.22, s.b.x));
    let wide = (0.013 + up * 0.34) * (0.62 + 0.75 * heap);
    let big = wave_tile(vec2<f32>(lean * 2.3 + 0.3, up * 2.1 - t * 0.014) + s.b.x);
    let small = wave_tile(vec2<f32>(lean * 6.1 - 0.2, up * 5.3 - t * 0.045) + s.b.x);
    let billow = 0.68 * big + 0.32 * small;
    let edge = abs(lean) / (wide * (0.45 + 1.2 * billow.w));
    var ash = smoothstep(1.05, 0.55, edge) * smoothstep(-0.004, 0.012, vent.y) * smoothstep(0.42, 0.16, up) * (0.62 + 0.4 * heap);
    // The last burst's own, black, rolling up off the crater.
    let risen = 0.058 * (1.0 - exp(-b.x * 0.55)) + 0.007 * b.x;
    let ball = (vec2<f32>(lean, vent.y - risen) + 0.030 * billow.xy) / (0.009 + 0.016 * sqrt(b.x) * (0.6 + 0.6 * b.y));
    let puff = smoothstep(1.15, 0.45, length(ball) + 0.9 * (0.45 - billow.w)) * smoothstep(6.0, 2.0, b.x) * smoothstep(0.0, 0.25, b.x) * b.y;
    ash = max(ash, min(1.25 * puff, 0.97));
    let turned = clamp(0.5 - billow.y * 4.2, 0.0, 1.0);
    var colour = (u.horizon.rgb * 0.5 + vec3<f32>(0.020, 0.018, 0.019)) * (0.42 + 1.15 * billow.w) * (1.0 - 0.45 * puff)
        + vec3<f32>(1.0, 0.24, 0.05) * (exp(-up * 24.0) * 0.55 + exp(-up * 8.0) * 0.38 * turned * turned) * v.beat;
    // Lightning in it, now and then (`c`: how bright, how high).
    let struck = vec2<f32>(lean, up - s.c.y);
    colour += vec3<f32>(0.6, 0.62, 1.0) * s.c.x * exp(-dot(struck, struck) * 400.0) * (0.3 + billow.w) * 1.5;
    var heat = 0.0;
    // The first of it a jet; and a little spatter at the lip all the while.
    let jet = vent.x / (0.0035 + 0.16 * up);
    if (abs(jet) < 2.5) {
        let spatter = 0.6 + 0.8 * grit(vec2<f32>(vent.x * 420.0, vent.y * 260.0 - t * 5.0));
        heat += exp(-jet * jet - up * 30.0 / max(b.y, 0.2)) * smoothstep(0.0, 0.1, b.x) * exp(-b.x * 1.7) * b.y * spatter * 1.5;
        heat += exp(-jet * jet - up * 170.0) * 0.55 * spatter;
    }
    let light = colour * ash * (1.0 - min(0.5 * heat, 0.8)) + molten(min(heat, 1.25)) * smoothstep(-0.02, 0.0, vent.y);
    return vec4<f32>(light, ash * 0.85);
}

// A clot of lava a burst throws up (`a`: the crater on the level glass, field
// units a radian there, how high the crater stands; `b` as the volcano's): up
// and over in an arc, a streak from where it was a moment ago. Those that
// come down this side lie on the flank and go dark.
@vertex
fn vs_bomb(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> BitVarying {
    let index = i / MANY;
    let n = i % MANY;
    let s = u.shapes[index];
    let hard = s.b.z;
    let k = n * 5u + u32(s.b.x * 97.0) + u32(hard * 9973.0) * 7u;
    let h = vec4<f32>(strewn(k), strewn(k + 1u), strewn(k + 2u), strewn(k + 3u));
    let age = s.b.y - 0.75 * h.x * h.x;
    let c = corner(v);
    var out = BitVarying(vec4<f32>(0.0), index, c, vec4<f32>(0.0));
    if (age <= 0.0 || age > 5.0 || strewn(k + 4u) > 0.35 + 0.65 * hard) {
        return out;
    }
    // Most go nearly straight up, a few far out.
    let aim = 1.15 * (h.y - 0.5) * (0.35 + 1.3 * abs(h.y - 0.5));
    let speed = (0.040 + 0.055 * hard) * (0.45 + 0.65 * h.z);
    let from_ = vec2<f32>(sin(aim), cos(aim)) * speed;
    const FALL: f32 = 0.034;
    // Down to the flank, which falls away the further out: when it gets there.
    let steep = 0.9 * abs(from_.x) + 0.012 * h.w;
    let lands = (from_.y + steep) / FALL;
    let now_ = min(age, lands);
    let before = clamp(age - 0.13, 0.0, lands);
    let head = from_ * now_ - vec2<f32>(0.0, FALL * now_ * now_);
    let tail = from_ * before - vec2<f32>(0.0, FALL * before * before);
    let along = head - tail;
    let run = normalize(along + vec2<f32>(1e-6, 1e-5));
    let wide = (0.0011 + 0.0013 * h.w * h.w) * s.a.z;
    let q = s.a.xy + select(tail, head, c.x > 0.0) * s.a.z + run * c.x * wide + vec2<f32>(-run.y, run.x) * c.y * wide;
    let lying = max(age - lands, 0.0);
    out.position = on_glass(q);
    // It cools as it flies, and faster once it lies.
    out.look = vec4<f32>(exp(-0.42 * now_ - 1.5 * lying) * (0.55 + 0.6 * h.w), length(along) * s.a.z / wide, 0.0, 0.0);
    return out;
}

@fragment
fn fs_sight_bomb(in: BitVarying) -> @location(0) vec4<f32> {
    // In half its widths from the head: round there, thinning out behind.
    let long = 0.5 * in.look.y + 1.0;
    let back = max((1.0 - in.at.x) * long - 1.0, 0.0);
    let ahead = max(in.at.x * long - long + 1.0, 0.0);
    let trail = exp(-1.6 * back / long);
    let line = exp(-3.0 * (in.at.y * in.at.y + ahead * ahead)) * trail * trail;
    return vec4<f32>(molten(in.look.x * line), 0.0);
}

// The mountain, its flanks steepening to a broken crater: black rock, split
// by gullies that fan out down it, seen by the moon and by its own fire. Its
// lava creeps down it in channels, crusted over and splitting open, one of
// them as far as the sea, which steams.
@fragment
fn fs_sight_volcano(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let v = eruption(in, s);
    let h = s.a.z;
    let e = v.e;
    let t = s.a.w;
    let x = v.vent.x / s.a.y;
    let pixel = u.frame.w * u.optics.x;
    // Well over its slope, or under the sea, there is none of it.
    if (e < 0.0 || e > h * (1.1 * exp(-abs(x) * 3.4) + 0.12) + pixel) {
        return vec4<f32>(0.0);
    }
    let rough = grit(vec2<f32>(x * 21.0, s.b.x)) - 0.5 + 0.4 * (grit(vec2<f32>(x * 57.0, s.b.x + 5.0)) - 0.5);
    // A shoulder on one side, where it once broke out; a lip higher on the
    // other.
    let shoulder = (x + 0.36) / 0.13;
    let top = min(h * ((exp(-abs(x) * 3.4) - 0.034) * 1.1 + 0.07 * exp(-shoulder * shoulder) + 0.035 * rough * smoothstep(0.0, 0.2, abs(x))),
        h * (0.855 + 0.05 * rough + 0.35 * x));
    let cone = smoothstep(top + pixel, top - pixel, e) * step(0.0, e) * smoothstep(1.0, 0.8, abs(x));
    if (cone <= 0.0) {
        return vec4<f32>(0.0);
    }
    let depth = clamp(1.0 - e / (h * 0.86), 0.0, 1.0);
    // Its gullies: across them, and down.
    let fan = x / (0.07 + 0.75 * depth);
    let bend = grit(vec2<f32>(fan * 2.6, depth * 3.4) + s.b.x);
    let gully = vec2<f32>(fan * 6.5 + 1.1 * bend, depth * 3.6);
    let large = facet(gully * vec2<f32>(1.0, 0.8) + s.b.x);
    let small = facet(vec2<f32>(x * 44.0 + bend, e / h * 17.0) + s.b.x);
    let grain = grit(vec2<f32>(x * s.a.y, e) / pixel * vec2<f32>(0.5, 0.33));
    let turned = 0.62 * large.xy + 0.38 * small.xy;
    let open_ = mix(0.45, 1.0, smoothstep(0.0, 0.22, large.z)) * (0.72 + 0.56 * grain);
    // The channels.
    let sway = 0.22 * sin(depth * vec2<f32>(7.0, 9.0) + s.b.x * vec2<f32>(1.9, 0.7)) + 0.10 * sin(depth * vec2<f32>(17.0, 15.0) + s.b.x);
    let twist = 0.022 * sin(depth * 41.0 + s.b.x) + 0.014 * sin(depth * 73.0);
    let channel = x / (0.05 + 0.55 * depth) + 0.55 * sway.x + twist;
    let other = channel - 0.55 * sway.x + 0.65 * sway.y;
    let off = abs(vec3<f32>(channel + 0.28, other - 0.42, channel - 0.02 - 0.5 * depth));
    let reach = vec3<f32>(1.0, smoothstep(0.80, 0.62, depth), smoothstep(0.62, 0.42, depth));
    let thin = vec3<f32>(0.050, 0.036, 0.030) * (0.75 + 0.5 * bend);
    let core = exp(-off * off / (thin * thin)) * reach;
    let flow = max(core.x, max(core.y, core.z));
    // Crust over it, and where it splits; brighter as a surge comes down.
    let crust = facet(vec2<f32>(channel * 15.0, depth * 12.0 - t * 0.05));
    let split = smoothstep(0.34, 0.04, crust.z);
    let surge = grit(vec2<f32>(depth * 5.0 - t * 0.09, s.b.x + 3.0));
    let heat = flow * (0.34 + 0.42 * split + 0.60 * exp(-depth * 7.0)) * (0.45 + 0.9 * surge) * (1.0 - 0.45 * depth);
    // What it lights: the rock along it, and all about the crater.
    let near = dot(exp(-off * vec3<f32>(5.0, 6.0, 7.0)) * reach, vec3<f32>(1.0, 0.8, 0.7)) * (1.0 - 0.45 * depth);
    let side = sign(channel + 0.05);
    let fire = clamp(0.5 - 0.9 * turned.x * side + 0.5 * turned.y, 0.0, 1.0);
    let crater = exp(-length(v.vent * vec2<f32>(1.0, 0.8)) * 17.0) * v.beat;
    let moon = clamp(0.30 + 1.1 * turned.x * sign(u.light.x - s.a.x) + 0.45 * turned.y, 0.03, 1.0) * (0.35 + 0.65 * u.light.w);
    let basalt = mix(vec3<f32>(0.11, 0.11, 0.13), vec3<f32>(0.21, 0.19, 0.19), grain) * open_;
    var colour = basalt * (u.cloud_shade.rgb * 0.55 + u.cloud_lit.rgb * 0.75 * moon)
        + vec3<f32>(1.0, 0.25, 0.05) * open_ * fire * (0.10 * near + 0.34 * crater);
    colour += molten(min(heat, 1.2));
    // Steam where the first comes to the sea.
    let shore = vec2<f32>((channel + 0.28) * 5.0 - e / h * 5.0, e / h * 7.0);
    let steam = exp(-dot(shore, shore)) * smoothstep(0.15, 0.75, grit(vec2<f32>(x * 26.0 - t * 0.12, e / h * 9.0 - t * 0.35)));
    colour = mix(colour, u.cloud_lit.rgb * 0.30 + vec3<f32>(0.75, 0.24, 0.08) * exp(-e / h * 9.0) * 0.8, 0.75 * steam);
    // Hazed a little, its far foot most.
    return paint(colour, cone, 0.26 * exp(-e * 22.0));
}

// In the sea: the fire's own light, drawn out down it, and the glow over it.
@fragment
fn fs_sight_ember(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let f = spot(in.position.xy);
    let v = eruption(in, s);
    let w = shine(f);
    let x = (v.vent.x + w.x * 0.10) / (0.022 - v.e * 0.35);
    let path = exp(-x * x) * (0.30 + 1.6 * w.z * w.z) * exp(v.e * 7.0);
    let wide = exp(-abs(v.vent.x) * 7.0) * w.z * exp(v.e * 9.0) * 0.22;
    let ends = smoothstep(0.26, 0.13, abs(v.vent.x)) * step(v.e, 0.0) * runs_out(f, s);
    return vec4<f32>(vec3<f32>(1.0, 0.33, 0.07) * ((path * 0.95 + wide) * v.beat * ends), 0.0);
}

// The Flying Dutchman (`a`: her waterline amidships and field units a metre;
// `b`: which way she goes, how much of her shows, her length, seconds; `c`:
// a seed, how far she rolls, how bright her light burns): an old East Indiaman, her hull black with age, her canvas in
// tatters on its yards, half lost in the fog she brings with her; and in her
// a cold light with no lamp to it, on the canvas over it and on the water.
@fragment
fn fs_sight_ghost(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let f = spot(in.position.xy);
    var q = (level(f) - s.a.xy) / s.a.z;
    let w = u.frame.w / s.a.z;
    let L = s.b.z;
    let t = s.b.w;
    let cold = vec3<f32>(0.42, 0.74, 0.68);
    let air = u.horizon.rgb;
    if (q.y < 0.0) {
        // Her dark on the water, broken by it, and what light she has.
        let sea_ = shine(f);
        let x = q.x * s.b.x + sea_.x * 22.0;
        let y = -q.y / L;
        let under = exp(-pow(abs(x) / (L * 0.46), 6.0)) * exp(-y * 5.0);
        let stern = (x + L * 0.42) / (L * 0.07);
        let light = (exp(-stern * stern) * 0.55 + under * 0.12) * exp(-y * 3.4) * (0.15 + sea_.z * sea_.z) * smoothstep(0.80, 0.5, y);
        return vec4<f32>(cold * light * 0.42, under * 0.45) * s.b.y;
    }
    q.x *= s.b.x;
    // She rolls, slowly, and more aloft.
    q.x -= q.y * s.c.y;
    let grain = wave_tile(q * vec2<f32>(0.016, 0.055) + s.c.x);
    let along = q.x / (L * 0.5);

    // Her hull: a long sheer up to a high carved stern, a round bow with a
    // beak under the bowsprit.
    let deck = L * (0.066 + 0.040 * along * along
        + 0.030 * smoothstep(-0.44, -0.46, along) + 0.026 * smoothstep(-0.70, -0.72, along)
        + 0.016 * smoothstep(0.60, 0.62, along));
    let stem = L * (0.405 + 0.050 * sqrt(clamp(q.y / (L * 0.11), 0.0, 1.2)));
    let hull = max(q.y - deck, max(-q.x - L * (0.455 + 0.035 * q.y / (L * 0.15)), q.x - stem));
    let beak = segment(q, vec2<f32>(L * 0.44, L * 0.070), vec2<f32>(L * 0.505, L * 0.105)).x - 0.55;
    let sprit = segment(q, vec2<f32>(L * 0.42, L * 0.105), vec2<f32>(L * 0.66, L * 0.205)).x - 0.30;

    // The nearest of her masts, the mizzen the shortest, a topmast on each.
    let m = clamp(round(q.x / (L * 0.29)), -1.0, 1.0);
    let step_ = m * L * 0.29;
    let dx = q.x - step_;
    let high = L * (0.74 - 0.045 * abs(m) - 0.045 * step(m, -0.5));
    let mast = max(abs(dx) - mix(0.52, 0.20, q.y / high), q.y - high);
    let top = max(abs(dx) - 1.7, abs(q.y - high * 0.52) - 0.30);
    // Three yards on it, hanging a little askew.
    let low = L * 0.155;
    let tier = (high - low - 2.0) / 3.0;
    let k = clamp(floor((q.y - low) / tier), 0.0, 2.0);
    let askew = (hash22(vec2<f32>(m + 3.0, k + s.c.x)).x - 0.5) * 0.14;
    let y = q.y - low - k * tier + dx * askew;
    let half = L * 0.135 * (1.0 - 0.21 * k);
    let yard = max(abs(dx) - half * 1.10, abs(y - tier * 0.95) - 0.24);
    // Her canvas: bellied, its foot cut in an arch and frayed, its seams
    // showing, holes worn in it, whole cloths gone.
    let cloth = wave_tile(vec2<f32>(dx * 0.030 + m * 0.37, q.y * 0.026 + t * 0.0025) + s.c.x);
    let rag = wave_tile(vec2<f32>(dx * 0.11 + m * 0.21, k * 0.31 + t * 0.006) + s.c.x * 1.7);
    let u_ = dx / half;
    let leech = half * (0.98 - 0.10 * (1.0 - y / tier)) - 1.1 * cloth.z;
    let foot = tier * (0.10 + 0.13 * (1.0 - u_ * u_)) + tier * 0.55 * smoothstep(0.42, 0.95, rag.w);
    let sail = max(abs(dx) - leech, max(foot - y, y - tier * 0.93));
    let whole = smoothstep(0.20, 0.30, cloth.w + 0.10 * (y / tier));
    let canvas = cover(sail, w) * whole;
    // A jib in ribbons on the forestay.
    let on_stay = (q.x - L * 0.31) / (L * 0.31);
    let stay_y = mix(L * 0.62, L * 0.19, on_stay);
    let jib = max(max(q.y - stay_y, L * (0.20 + 0.30 * (1.0 - on_stay)) - q.y + 5.0 * rag.w), max(0.10 - on_stay, on_stay - 0.86) * L * 0.31);
    let ribbons = cover(jib, w) * smoothstep(0.24, 0.36, cloth.w) * 0.8;

    // Her rigging, finer than a pixel: the shrouds and their ratlines up to
    // each top, the stays from mast to mast.
    let up = q.y / (high * 0.52);
    let spread = 5.2 * (1.0 - up);
    let shroud = abs(fract(dx / max(spread, 0.4) * 2.0 + 0.5) - 0.5) * max(spread, 0.4) * 0.5;
    let rung = abs(fract(q.y / 1.5) - 0.5) * 1.5;
    let in_shrouds = step(abs(dx), spread) * step(deck, q.y) * step(up, 1.0);
    let ropes = in_shrouds * max(cover(shroud - 0.07, w), 0.45 * cover(rung - 0.05, w));
    let stays = min(
        min(segment(q, vec2<f32>(0.0, L * 0.70), vec2<f32>(L * 0.29, L * 0.36)).x, segment(q, vec2<f32>(-L * 0.29, L * 0.62), vec2<f32>(0.0, L * 0.37)).x),
        min(segment(q, vec2<f32>(L * 0.29, L * 0.66), vec2<f32>(L * 0.64, L * 0.197)).x, segment(q, vec2<f32>(L * 0.29, L * 0.36), vec2<f32>(L * 0.54, L * 0.155)).x),
    );
    let lines = clamp(ropes + cover(stays - 0.06, w), 0.0, 1.0) * 0.75;

    // The fog about her, thickest at her waterline, drifting aft.
    let fog_ = wave_tile(vec2<f32>(q.x * 0.0085 + t * 0.012, q.y * 0.022 - t * 0.003) + s.c.x * 1.3).w;
    let bank = wave_tile(vec2<f32>(q.x * 0.0040 - t * 0.006, q.y * 0.012 + 0.4) + s.c.x).w;
    let veil = clamp(smoothstep(0.42, 0.80, bank) * 0.55 + exp(-q.y / (L * 0.055)) * (0.35 + 0.65 * fog_), 0.0, 0.92);

    // Lit by the night's own light, and from the waist by hers.
    let from_ = (q - vec2<f32>(-L * 0.10, L * 0.10)) / vec2<f32>(L * 0.46, L * 0.36);
    let hers = exp(-dot(from_, from_)) * s.c.z;
    let fold = clamp(0.62 + 0.30 * u_ + cloth.x * 1.8, 0.15, 1.2);
    let seam = 1.0 - 0.22 * smoothstep(0.38, 0.5, abs(fract(dx / 1.9) - 0.5));
    let stain = 0.55 + 0.75 * grain.w;
    let sailcloth = (air * 0.85 + cold * (0.035 + 0.20 * hers)) * fold * seam * stain;
    let wood = air * 0.22 + cold * 0.018 * (0.4 + grain.w);
    // Her side: wales along it, a band of old paint, the ports in it open.
    let row = q.y - L * (0.040 + 0.030 * along * along);
    let wale = smoothstep(0.25, 0.05, abs(row + 1.3)) + smoothstep(0.25, 0.05, abs(row - 1.45));
    let band = smoothstep(1.2, 0.9, abs(row)) * (0.3 + 0.7 * grain.w);
    let port = max(abs(fract(q.x / 3.9) - 0.5) * 3.9 - 0.62, abs(row) - 0.60);
    let gun = cover(port, w) * step(abs(along + 0.03), 0.74);
    var side = wood * (0.55 + 0.9 * grain.w) + (air * 0.30 + cold * 0.022) * (0.5 * wale + band);
    side = mix(side, cold * vec3<f32>(1.0, 0.95, 0.72) * (0.10 + 0.24 * hers), gun);
    // The stern's windows, and the lantern over them.
    let cabin = cover(max(abs(fract(q.x / 1.9) - 0.5) * 1.9 - 0.55, abs(q.y - deck + 2.1) - 0.65), w) * step(along, -0.74) * step(-0.94, along);
    side += cold * vec3<f32>(1.25, 1.0, 0.70) * cabin * 0.42;

    let timber = cover(min(min(min(mast, yard), min(beak, sprit)), top), w);
    let body = cover(hull, w);
    var colour = sailcloth * (1.0 + 0.1 * ribbons);
    var shown = max(canvas * 0.90, ribbons * 0.7);
    colour = mix(colour, wood, lines * (1.0 - 0.5 * shown));
    shown = max(shown, lines);
    colour = mix(colour, wood * 0.9 + cold * 0.05 * hers, timber);
    shown = max(shown, timber);
    colour = mix(colour, side, body);
    shown = max(shown, body);
    colour = mix(colour, air * 1.02, veil);
    shown *= 1.0 - 0.75 * veil;
    // What of it the fog about her spreads: hers, the lantern's, and the
    // corposants at her mastheads.
    let lantern = length(q - vec2<f32>(-L * 0.475, L * 0.195));
    let tip = length(vec2<f32>(dx, q.y - high));
    let flicker = 0.7 + 0.3 * sin(t * (2.6 + m) + m * 2.0);
    var haze = cold * hers * (0.020 + 0.085 * fog_ * fog_);
    haze += cold * vec3<f32>(1.3, 1.0, 0.62) * (exp(-lantern * lantern * 1.6) * 0.9 + exp(-lantern * 0.42) * 0.12);
    haze += vec3<f32>(0.55, 0.85, 1.0) * (exp(-tip * tip * 2.2) * 0.55 + exp(-tip * 0.8) * 0.07) * flicker;
    // None of it cut off at her quad's edge.
    let r = vec2<f32>(q.x / (L * 0.70), (q.y - L * 0.34) / (L * 0.50));
    haze *= smoothstep(1.0, 0.72, max(abs(r.x), abs(r.y)));
    return vec4<f32>(colour * shown + haze, shown) * s.b.y;
}

// How high a great iceberg stands at `x`, its middle 0 and its ends +-1, for
// its height: a leaning peak, a saddle, a spire.
fn berg_top(x: f32, broad: f32, fine: f32) -> f32 {
    let peak = 1.0 - pow(abs(x + 0.34) / select(0.50, 0.60, x > -0.34), 1.5);
    let shoulder = 0.62 - abs(x + 0.02) * 1.3;
    let spire = 0.74 - pow(abs(x - 0.55) * 2.3, 1.2);
    let saddle = 0.40 * smoothstep(0.98, 0.72, abs(x));
    return max(max(peak, shoulder), max(spire, saddle)) * (0.72 + 0.6 * broad) + 0.13 * (fine - 0.4);
}

// A great iceberg close by (`a`: its waterline amidships, field units a
// metre, haze; `b`: half its length and its height in metres, a seed): lit
// faces and blue ones, bluest in its cracks and through the arch worn in it;
// ice glowing green under the water, and its image in the sea.
@fragment
fn fs_sight_berg(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let f = spot(in.position.xy);
    var q = (level(f) - s.a.xy) / s.a.z;
    let w = u.frame.w / s.a.z;
    let below = q.y < 0.0;
    let deep = max(-q.y, 0.0) / s.b.y;
    if (below) {
        let sea_ = shine(f);
        q = vec2<f32>(q.x + sea_.x * 30.0, -q.y * (1.0 + sea_.y * 1.5));
    }
    let seed = s.b.z;
    let x = q.x / s.b.x;
    let y = q.y / s.b.y;
    let ridge = wave_tile(vec2<f32>(x * 0.21, 0.17) + seed);
    let teeth = wave_tile(vec2<f32>(x * 0.8, 0.61) + seed).w;
    let top = berg_top(x, ridge.w, teeth);
    // The arch, worn through its saddle.
    let hole = (x - 0.215) / 0.105;
    let arch = 0.27 * (1.0 - hole * hole) - y;
    let dist = max((y - top) * 0.6, arch * 0.6) * s.b.y;
    let alpha = cover(dist, w) * step(abs(x), 1.0);
    let lit = u.cloud_lit.rgb;
    let green = exp(-deep * 7.0) * smoothstep(1.02, 0.75, abs(x)) * select(0.0, 1.0, below);
    if (alpha <= 0.0 && green < 0.01) {
        return vec4<f32>(0.0);
    }
    // Its faces: great planes, broken smaller and smaller, turned to the
    // light or away; each peak's lit side and its other.
    let side = sign(u.light.x + 1e-4);
    let plane = wave_tile(vec2<f32>(x * 0.33 + y * 0.12, y * 0.26 - x * 0.05) + seed);
    let chip = wave_tile(vec2<f32>(x * 1.2 - y * 0.35, y * 0.9 + x * 0.2) + seed * 1.3);
    let crown = select(-0.34, 0.55, x > 0.24);
    let turned = clamp((x - crown) * side * 1.6, -0.3, 0.3);
    let facing = clamp(0.55 + turned + (plane.x * side + plane.y) * 2.2 + (chip.x * side + chip.y) * 1.1 + (chip.z - 0.5) * 0.10, 0.0, 1.0);
    let shade = vec3<f32>(0.24, 0.45, 0.62) * lit;
    let half_ = vec3<f32>(0.58, 0.76, 0.86) * lit;
    let bright = vec3<f32>(1.12, 1.10, 1.05) * lit;
    var colour = mix(mix(shade, half_, smoothstep(0.0, 0.5, facing)), bright, smoothstep(0.45, 0.95, facing));
    // Old ice: blue in cracks and in layers tilted through it, and glowing
    // round the arch.
    let crack = smoothstep(0.035, 0.0, abs(plane.w - 0.40)) * smoothstep(0.25, 0.5, chip.w);
    let layer = smoothstep(0.86, 0.95, sin((y + x * 0.22 + plane.w * 0.10) * 24.0)) * 0.45;
    let inside = exp(-max(-arch, 0.0) * 13.0) * step(abs(hole), 1.6) * step(y, 0.45);
    colour = mix(colour, vec3<f32>(0.04, 0.42, 0.84) * lit, clamp(crack * 0.6 + layer * 0.6 + inside * 0.8, 0.0, 0.9));
    // Snow lying on its tops; a notch the waves have cut along its foot.
    colour = mix(colour, bright * 1.08, smoothstep(-0.06, -0.015, y - top) * 0.75);
    colour = mix(colour, vec3<f32>(0.05, 0.42, 0.52) * lit, smoothstep(0.040, 0.012, y) * 0.75);
    if (!below) {
        return paint(colour, alpha, s.a.w);
    }
    // Under the water: its foot shining up green, over its broken image.
    let image = alpha * 0.40 * exp(-deep * 1.3);
    let shown = max(image, green * 0.75);
    let water = mix(mix(colour, u.water.rgb, 0.4), vec3<f32>(0.05, 0.52, 0.55) * lit, green / max(green + image, 1e-3));
    return paint(water, shown, s.a.w);
}

// A harbour town at night along the horizon (`a`: its middle there on the
// level glass, how much of it shows, seconds; `b.x`: a seed): its windows
// and quays, and their lights drawn out in the water.
@fragment
fn fs_sight_town(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let p = level(spot(in.position.xy)) - s.a.xy;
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
    let grid = vec2<f32>(p.x * 62.0, select(y * 84.0, 0.5, below));
    let cell = floor(grid);
    let h = hash22(cell + floor(s.b.x));
    let off = (fract(grid) - 0.3 - 0.4 * h) * vec2<f32>(1.0, select(1.0, 0.0, below));
    let there = smoothstep(0.62, 0.95, h.x) * step((cell.y + 0.8) / 84.0, hill);
    let light = there * exp(-dot(off, off) * 14.0) * (0.35 + 0.5 * h.y);
    let tint = mix(vec3<f32>(1.0, 0.62, 0.25), vec3<f32>(1.0, 0.92, 0.78), h.x);
    let haze = exp(-abs(p.y) / 0.03) * ends * 0.10;
    let body = cover(p.y - hill, 0.004) * select(1.0, 0.0, below) * 0.7 * s.a.z;
    let shine = tint * light * drawn * ends * 1.7 + vec3<f32>(1.0, 0.6, 0.3) * haze * drawn;
    return vec4<f32>(shine * s.a.z + u.zenith.rgb * 0.25 * body, body);
}

// A burst's light on the sea (`a`: where it is over, the horizon's height
// there, how far it reaches, seconds since; `b`: its colour). Only light.
@fragment
fn fs_sight_shine(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let f = spot(in.position.xy);
    let p = level(f);
    let age = s.a.w;
    let life = exp(-age * 1.15) * smoothstep(3.2, 2.2, age);
    let near = s.a.y - p.y;
    let w = glimmer(f);
    let x = (p.x - s.a.x + w.x * 0.3) / (s.a.z * 0.55);
    let light = exp(-x * x) * exp(-near * 5.0) * (0.08 + 1.4 * w.z * w.z) * smoothstep(0.0, 0.01, near) * smoothstep(0.46, 0.3, near);
    return vec4<f32>(s.b.rgb * light * life * 1.2, 0.0);
}

// A spark of a shell bursting (`a`: its middle on the level glass, how far it
// reaches, seconds since; `b`: its colour, a seed; `c.x`: 0 a peony, 1 a
// willow, drooping): flung out in a ball, slowed by the air, falling, a
// streak from where it was a moment ago; the first is the flash itself.
@vertex
fn vs_spark(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> BitVarying {
    let index = i / MANY;
    let n = i % MANY;
    let s = u.shapes[index];
    let age = s.a.w;
    let c = corner(v);
    if (n == 0u) {
        return BitVarying(on_glass(s.a.xy + c * s.a.z), index, c, vec4<f32>(0.0, 0.0, 0.0, -1.0));
    }
    // Evenly over a ball, by the golden angle.
    let k = f32(n) - 0.5;
    let h = hash22(vec2<f32>(k, s.b.w));
    let z = 1.0 - 2.0 * k / 96.0;
    let around = k * 2.399963 + s.b.w;
    let way = vec2<f32>(cos(around), sin(around)) * sqrt(max(1.0 - z * z, 0.0));
    let willow = s.c.x > 0.5;
    let drag = select(3.0, 2.0, willow);
    let fall = select(0.035, 0.085, willow);
    let far = 0.88 + 0.16 * h.y;
    let before = max(age - select(0.32, 0.95, willow), 0.0);
    let head = way * far * (1.0 - exp(-age * drag)) - vec2<f32>(0.0, fall * age * age);
    let tail = way * far * (1.0 - exp(-before * drag)) - vec2<f32>(0.0, fall * before * before);
    let along = head - tail;
    let run = normalize(along + vec2<f32>(1e-5, 0.0));
    let wide = 0.0052 + 0.0018 * h.x;
    let end = select(tail - run * wide / s.a.z, head + run * wide / s.a.z, c.x > 0.0);
    let q = s.a.xy + end * s.a.z + vec2<f32>(-run.y, run.x) * c.y * wide;
    let life = exp(-age * (0.9 + 0.5 * h.x)) * smoothstep(3.2, 2.0 + h.y, age);
    let twinkle = 0.6 + 0.4 * sin(age * 31.0 + h.x * 60.0);
    let long = length(along) * s.a.z / wide;
    return BitVarying(on_glass(q), index, vec2<f32>(c.x, c.y), vec4<f32>(life, twinkle, 2.0 / (long + 2.0), 0.0));
}

@fragment
fn fs_sight_burst(in: BitVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let colour = select(s.b.rgb, vec3<f32>(1.0, 0.66, 0.25), s.c.x > 0.5);
    if (in.look.w < 0.0) {
        let r2 = dot(in.at, in.at);
        let flash = exp(-r2 * 26.0) * exp(-s.a.w * 7.0) * 3.0 + exp(-r2 * 3.2) * exp(-s.a.w * 2.0) * 0.30 * smoothstep(1.0, 0.6, r2);
        return vec4<f32>(mix(colour, vec3<f32>(1.0), 0.4) * flash, 0.0);
    }
    let along = in.at.x * 0.5 + 0.5;
    let line = exp(-in.at.y * in.at.y * 4.0) * along * along * 0.75;
    // The spark at its head, round.
    let o = vec2<f32>((1.0 - along) / in.look.z - 0.5, in.at.y * 0.9);
    let tip = exp(-dot(o, o) * 3.5) * in.look.y;
    return vec4<f32>((colour * line * 1.5 + mix(colour, vec3<f32>(1.0), 0.55) * tip * 2.6) * in.look.x, 0.0);
}

// Paper lanterns (`a`: the horizon's height on the level glass, how much of
// them shows, how long they have been rising, which way the wind takes them;
// `b`: a seed, seconds): each drawn twice, itself and its light in the sea.
@vertex
fn vs_lantern(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> BitVarying {
    let index = i / MANY;
    let n = (i % MANY) / 2u;
    let mirrored = i % 2u == 1u;
    let s = u.shapes[index];
    let h = hash22(vec2<f32>(f32(n), s.b.x));
    let g = hash22(vec2<f32>(s.b.x, f32(n) + 0.5));
    // Many far off and small, a few close by.
    let near = g.x * g.x * g.x * g.x;
    let size = 0.0055 + 0.034 * near;
    let up = fract(h.y + s.a.z * (0.0035 + 0.012 * near));
    let far = 1.0 + 2.0 * near;
    let drift = s.a.w * (s.a.z * 0.0028 * far + up * 0.22) + 0.007 * sin(s.b.y * 0.7 + g.y * 40.0);
    let x = (fract(h.x + drift / 2.4) - 0.5) * 2.4;
    let y = up * up * 0.4 + up * 1.15;
    // Fewer the higher; coming out of the water's edge, not popping.
    let shown = s.a.y * smoothstep(1.0, 0.75, up) * smoothstep(0.0, 0.03, up) * step(g.y, 1.15 - 0.7 * up);
    let c = corner(v);
    if (shown <= 0.0) {
        return BitVarying(vec4<f32>(2.0, 2.0, 0.0, 1.0), index, c, vec4<f32>(0.0));
    }
    let flicker = 0.88 + 0.12 * sin(s.b.y * 7.0 + g.y * 50.0);
    if (mirrored) {
        let reach = vec2<f32>(size * 2.6, size * 5.0 + 0.02);
        // Faded out by its ends.
        let at = c * vec2<f32>(1.0, 0.92);
        let q = vec2<f32>(x, s.a.x - y * 0.62 - 0.01) + at * reach;
        return BitVarying(on_glass(q), index, at, vec4<f32>(shown * flicker * exp(-y * 1.1), size, 1.0, 0.0));
    }
    let q = vec2<f32>(x, s.a.x + y) + c * size * 2.9;
    return BitVarying(on_glass(q), index, c * 2.9, vec4<f32>(shown * flicker, size, 0.0, 0.0));
}

@fragment
fn fs_sight_lanterns(in: BitVarying) -> @location(0) vec4<f32> {
    let o = in.at;
    if (in.look.z > 0.5) {
        let f = spot(in.position.xy);
        let w = glimmer(f);
        let x = o.x + w.x * 2.0;
        let light = exp(-x * x * 3.0) * smoothstep(1.0, 0.2, abs(o.y)) * (0.05 + 1.3 * w.z * w.z);
        return vec4<f32>(vec3<f32>(1.0, 0.45, 0.13) * light * in.look.x * 0.75, 0.0);
    }
    // A paper bag, wider at its shoulders and round at its crown, lit from
    // the flame in its mouth, its ribs showing.
    let wide = 0.68 + 0.17 * o.y - 0.22 * smoothstep(0.45, 1.05, o.y);
    let dist = max(abs(o.x) - wide, abs(o.y) - 1.0);
    let body = clamp(0.5 - dist * in.look.y / u.frame.w, 0.0, 1.0);
    let flame = 0.42 + 0.85 * exp(-(o.y + 1.0) * 1.2) * (1.0 - 0.45 * abs(o.x));
    let across = abs(o.x) / wide;
    let round_ = 1.0 - 0.35 * across * across * across;
    let warm = mix(vec3<f32>(1.0, 0.33, 0.07), vec3<f32>(1.0, 0.72, 0.32), clamp(flame * 1.2 - 0.45, 0.0, 1.0));
    let r2 = dot(o, o);
    let glow = exp(-r2 * 0.42) * 0.22 * smoothstep(8.4, 4.5, r2);
    let light = warm * body * flame * round_ * 1.55 + vec3<f32>(1.0, 0.42, 0.12) * glow;
    return vec4<f32>(light, body * 0.85) * in.look.x;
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
    let trim = mix(dark, mix(u.cloud_shade.rgb, u.cloud_lit.rgb, 0.45 + 0.3 * sign(q.y)) * 0.8, cover(fin, w));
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
    let p = level(spot(in.position.xy));
    var y = p.y - s.a.y;
    let up = s.a.z;
    let seed = s.b.z;
    let head = vec2<f32>(s.a.x + s.a.w * up * up, up);
    let bright = 1.0 - smoothstep(1.0, 1.35, up) * 0.6;
    if (y < 0.0) {
        let near = -y;
        let w = glimmer(spot(in.position.xy));
        let x = (p.x - s.a.x - 0.35 * (head.x - s.a.x) + w.x * 0.35) / (0.035 + near * 0.3);
        let light = exp(-x * x) * exp(-near * 4.2) * (0.08 + 1.4 * w.z * w.z) * smoothstep(0.0, 0.01, near);
        return vec4<f32>(vec3<f32>(1.0, 0.68, 0.36) * light * 1.3 * bright * s.b.y * runs_out(spot(in.position.xy), s), 0.0);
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
    light += (vec3<f32>(1.0, 0.86, 0.62) * (exp(-r * r / 0.00006) * 4.0 + exp(-r / 0.02) * 0.9) + vec3<f32>(1.0, 0.6, 0.3) * exp(-r / 0.11) * 0.22 * smoothstep(0.4, 0.15, r)) * bright;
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
    // A thick cloud before it still glows a little.
    let clear = mix(0.12, 1.0, beyond(ray(spot(in.position.xy))));
    return vec4<f32>(light * s.b.y, trail * 0.35 * s.b.y * (1.0 - hot)) * clear;
}

// Where a lighthouse's lamp is, metres from its rock's middle.
const LAMP: vec2<f32> = vec2<f32>(-4.0, 46.5);

// A lighthouse's beams going round (`a`: its rock's middle at the waterline,
// field units a metre; `b`: how far round its lamp has turned, how much
// shows, seconds; `c`: how much they point across, how much one blinds,
// how far above and below the lamp they reach, metres, how much the one
// to the right comes this way):
// long when they point across, short and wide as one comes
// round to the eye, when it blinds. Only light.
@fragment
fn fs_sight_sweep(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let o = local(in, s.a) - LAMP;
    let across = s.c.x;
    let blind = s.c.y;
    let r = length(o);
    let run = abs(o.x) / across;
    // How much the beam on this side comes this way: that one is wider and
    // brighter, the other narrows away.
    let comes = s.c.w * sign(o.x);
    let wide = 1.0 + run * (0.034 + 0.016 * comes);
    let spread = o.y / wide;
    // Rain and spindrift in them, sheeting down.
    let sheets = wave_tile(vec2<f32>(o.x * 0.013 + s.b.z * 0.05, o.y * 0.028 + s.b.z * 0.20));
    let sheet = sheets.w;
    let rain = 0.25 + 0.95 * sheet + 0.50 * sheets.z;
    // Its light thins out as it opens and is scattered on the way.
    let beam = exp(-spread * spread - run / (95.0 + 45.0 * comes)) * rain * (1.0 + 0.4 * comes)
        * smoothstep(0.03, 0.3, across) * smoothstep(0.5, 3.0, abs(o.x)) * 2.1 / (wide + 1.1);
    let glow = exp(-r / 2.6) * 1.2 + exp(-r / 11.0) * (0.14 + 1.5 * blind) * (0.5 + 0.7 * sheet) + exp(-r / 30.0) * 0.5 * blind;
    // Gone, bit by bit, by the edge of its quad.
    let end = 1.0 - smoothstep(0.25, 1.0, abs(o.y) / s.c.z);
    return vec4<f32>(vec3<f32>(1.0, 0.92, 0.74) * (beam * 0.62 + glow) * end * s.b.y, 0.0);
}

// Its light on the sea as its beam comes round (`a`: its bearing, how far
// under the horizon its foot is, which way the beam that comes this way
// points, to the right and towards the ship; `b.x`: how much of it shows): a
// streak that swings over the water. Only light.
@fragment
fn fs_sight_swept(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let f = spot(in.position.xy);
    let d = ray(f);
    let w = glimmer(f);
    let at = vec2<f32>(bearing(d) - s.a.x + 0.5 * w.x, -d.y - s.a.y + 0.25 * w.y);
    // Less close by, where the waves it lights are too large to glitter.
    let lit = beam_on_sea(at, s.a.z, s.a.w) * smoothstep(0.0, 0.01, -d.y) * (1.0 - 0.75 * smoothstep(0.18, 0.5, -d.y));
    // Brightest on the faces of the waves; the rest spray and rain over them.
    return vec4<f32>(vec3<f32>(1.0, 0.90, 0.68) * (lit * (0.08 + 0.62 * w.z * w.z) * s.b.x), 0.0);
}

// The lighthouse itself (`a`, `b` as its beams', and a seed): a white tower
// banded red on a ragged rock, lit by its own lamp off the rain; the seas
// bursting on it.
// Where `q` is in the sea that bursts up the rock, the one or the other (`g`),
// from its middle to its edge 1; how long since it struck, and its dice.
fn burst_at(q: vec2<f32>, t: f32, g: f32) -> vec4<f32> {
    let every = 5.3 + 1.9 * g;
    let beat = t / every + 0.5 * g;
    let since = fract(beat) * every;
    let h = hash21(vec2<f32>(floor(beat), 3.0 + g));
    let rise = (20.0 + 16.0 * h) * (1.0 - exp(-since * 2.4)) - 2.0 * since * since;
    return vec4<f32>((q - vec2<f32>(mix(-30.0, 24.0, h), 0.0)) / vec2<f32>(6.0 + since * 5.0, max(rise, 1.0)), since, h);
}

@fragment
fn fs_sight_lighthouse(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let f = spot(in.position.xy);
    let on = (level(f) - s.a.xy) / s.a.z;
    let w = u.frame.w / s.a.z;
    let t = s.b.z;
    let blind = s.c.y;
    // How rough the sea about it is, 0..1; and the waterline, which the
    // swell lifts and drops along the rock.
    let rough = smoothstep(0.05, 0.35, u.waves.y);
    // Most of its quad is the sky over the rock: nothing there but the tower
    // and what bursts over it, and nothing so deep under it.
    let slopes = 17.5 - 0.5 * sqrt((on.x + 3.0) * (on.x + 3.0) + 30.0);
    if (on.y < -21.0 || (on.y > max(slopes * 1.47, 0.0) + 6.0 && abs(on.x - LAMP.x) > 5.5
        && min(length(burst_at(on, t, 0.0).xy), length(burst_at(on, t, 1.0).xy)) >= 1.05)) {
        return vec4<f32>(0.0);
    }
    let lap = 0.9 + 0.16 * sin(on.x * 0.17 + t * 0.21) + 0.12 * sin(on.x * 0.43 - t * 0.37 + 1.0) + 0.06 * sin(on.x * 1.13 + t * 0.9);
    let line = (lap - 0.9) * mix(1.6, 5.0, rough);
    let below = on.y < line;
    var q = on;
    var sea_ = vec3<f32>(0.0);
    if (below) {
        // Its image in the water, broken by the waves.
        sea_ = glimmer(f);
        q = vec2<f32>(on.x + sea_.x * 26.0, (line - on.y) * 1.5 + sea_.y * 14.0 + line);
    }
    // By night the storm's own light is little; the lamp's comes back off
    // the rain onto the tower and the rock.
    let lamp_light = vec3<f32>(0.105, 0.095, 0.072) * (1.0 + 2.5 * blind);
    let crag = wave_tile(vec2<f32>(q.x * 0.013, 0.3) + s.b.w).w;
    let face = wave_tile(q * vec2<f32>(0.022, 0.034) + s.b.w);
    // Its shoulders run out under the water, not to an edge on it.
    let out = q.x + 3.0;
    let top = (17.5 - 0.5 * sqrt(out * out + 30.0)) * (0.72 + 0.75 * crag) + 5.0 * (face.w - 0.4) - 1.5;
    let rock = cover(q.y - top, w);
    // Split into blocks, a few metres across, and those again.
    var turned = vec2<f32>(0.0);
    var open_ = 1.0;
    if (rock > 0.0) {
        let large = facet(q * vec2<f32>(0.17, 0.13) + 0.8 * face.w + s.b.w);
        let small = facet(q * vec2<f32>(0.55, 0.42) + s.b.w);
        turned = 0.6 * large.xy + 0.4 * small.xy;
        open_ = mix(0.45, 1.0, smoothstep(0.0, 0.20, large.z)) * mix(0.70, 1.0, smoothstep(0.0, 0.22, small.z));
    }
    var colour = (u.cloud_shade.rgb * 0.36 + lamp_light * 0.55) * clamp(0.50 + 0.9 * turned.y - 0.7 * turned.x + 1.3 * (face.y - 0.6 * face.x), 0.08, 1.1) * open_;
    // The side turned to the light; and its foot, wet and weedy, dark.
    colour += u.cloud_lit.rgb * 0.16 * u.light.w * clamp(0.4 + 0.05 * out * sign(u.light.x) + (0.9 * turned.x + 0.7 * face.x) * sign(u.light.x), 0.0, 1.0) * open_;
    colour *= mix(0.32, 1.0, smoothstep(0.5, 5.5, q.y - line + 2.5 * (face.w - 0.5)));
    var alpha = rock;
    // The tower, tapering, its gallery and lantern.
    let ty = q.y - 10.0;
    let tx = q.x - LAMP.x;
    if (abs(tx) < 5.5) {
        let half = 4.3 - 0.052 * ty;
        let tower = cover(max(abs(tx) - half, max(-ty, ty - 33.0)), w);
        let gallery = max(abs(tx) - 3.9, abs(ty - 33.4) - 0.55);
        let lantern = max(abs(tx) - 2.1, abs(ty - 36.5) - 2.9);
        let roof = max(abs(tx) - (41.8 - ty) * 1.05, max(39.2 - ty, ty - 41.8));
        let curve = sqrt(max(1.0 - tx * tx / (half * half), 0.0));
        let band = step(0.5, fract(ty / 13.2 + 0.25));
        let coat = mix(vec3<f32>(0.95, 0.94, 0.9), vec3<f32>(0.80, 0.10, 0.07), band);
        let around = u.cloud_shade.rgb + lamp_light * (1.5 + 0.03 * ty);
        colour = mix(colour, coat * around * (0.35 + 0.75 * curve), tower);
        let iron = cover(min(gallery, roof), w);
        colour = mix(colour, around * 0.15, iron);
        let glass = cover(lantern, w) * (1.0 - iron);
        let bars = 0.75 + 0.25 * step(0.2, abs(fract(tx * 0.7) - 0.5));
        colour = mix(colour, vec3<f32>(2.4, 2.1, 1.5) * bars, glass);
        let window = cover(max(abs(tx + 0.4) - 0.5, abs(fract(ty / 9.0) * 9.0 - 4.5) - 0.9), w) * tower;
        colour = mix(colour, vec3<f32>(1.0, 0.66, 0.26), window);
        alpha = max(max(alpha, tower), max(iron, glass));
    }
    if (below) {
        // Over it the lamp's light on the water, and the foam left lying
        // round the rock in the lee of each sea.
        let deep = line - on.y;
        let x = (on.x - LAMP.x + sea_.x * 30.0) / (4.5 + deep * 0.22);
        let light = exp(-x * x) * (0.1 + 1.3 * sea_.z * sea_.z) * exp(-deep * 0.075);
        let round = length(vec2<f32>(out / mix(31.0, 38.0, rough), deep / mix(1.8, 5.0, rough)));
        let lying = smoothstep(1.0, 0.45, round) * smoothstep(0.32, 0.62, face.w + 0.18 * rough) * mix(0.55, 0.9, rough);
        let ends = smoothstep(21.0, 13.0, -on.y);
        let image = alpha * mix(0.85, 0.35, rough) * exp(-deep * 0.06) * (0.55 + 0.6 * sea_.z) * ends;
        let white = mix(u.horizon.rgb, u.cloud_lit.rgb, 0.6);
        let seen_ = image + lying - image * lying;
        let lit = mix(mix(colour, u.water.rgb, 0.35), white, lying / max(seen_, 1e-3));
        return (paint(lit, seen_, 0.12) + vec4<f32>(vec3<f32>(1.0, 0.85, 0.55) * light * (0.40 + 1.2 * blind + 0.45 * s.c.w * s.c.w * s.c.w * s.c.w) * ends, 0.0)) * s.b.y;
    }
    // Seas bursting up the rock, one after another, as rough as it is.
    var spray = 0.0;
    for (var k = 0; k < 2; k++) {
        let c = burst_at(q, t, f32(k));
        let since = c.z;
        let h = c.w;
        let from_ = length(c.xy);
        if (from_ >= 1.05) {
            continue;
        }
        let drops = wave_tile(q * vec2<f32>(0.035, 0.022) - vec2<f32>(0.0, since * 0.07) + h).w;
        spray += smoothstep(1.05, 0.15, from_) * smoothstep(0.18, 0.5, drops) * exp(-since * 0.6) * 1.6 * rough;
    }
    // The wash along the waterline, up the rock's gullies and back.
    let surge = 0.5 + 0.5 * sin(t * 0.9 + q.x * 0.13);
    let wash = smoothstep(mix(1.6, 7.0, rough) * (0.6 + 0.6 * surge), 0.0, q.y - line - mix(1.0, 4.0, rough) * (face.w - 0.35));
    // Only on the rock and close over it.
    spray = clamp(spray + wash * mix(0.7 * smoothstep(0.35, 0.7, lap * 0.5 + 0.5 * face.w), 0.8, rough) * cover(q.y - top - 2.5 * rough, 2.0 * w), 0.0, 1.0);
    let foam = mix(u.horizon.rgb, u.cloud_lit.rgb, 0.6) * 1.2 + lamp_light * 1.6;
    colour = mix(colour, foam, spray);
    alpha = max(alpha, spray);
    return paint(colour, alpha, 0.14) * s.b.y;
}

// An arm of the kraken (`a`: where it comes out of the sea, field units a
// metre, haze; `b`: how tall it stands in metres, how far it is up, seconds,
// a seed; `c.x`: which way it curls): a ribbon of quads along a spine that
// is followed up from below the water, each length of it turned a little
// more than the last; the first quad is the sea boiling at its foot.
const LENGTHS: f32 = 26.0;

@vertex
fn vs_arm(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> BitVarying {
    let index = i / MANY;
    let n = i % MANY;
    let s = u.shapes[index];
    let tall = s.b.x;
    let t = s.b.z;
    let c = corner(v);
    // The foot last, over the arm: it is the nearer.
    if (n == u32(LENGTHS)) {
        let q = s.a.xy + c * tall * vec2<f32>(0.34, 0.13) * s.a.z;
        return BitVarying(on_glass(q), index, c, vec4<f32>(-1.0, 0.0, 0.0, 0.0));
    }
    let curl = s.c.x;
    let end = n + select(0u, 1u, c.y > 0.0);
    var at = vec2<f32>(0.0, -tall * 1.15 * (1.0 - s.b.y) - tall * 0.08);
    var turn = 0.10 * sin(t * 0.7 + s.b.w) - 0.16 * curl;
    let step_ = tall * 1.55 / LENGTHS;
    for (var k = 0u; k < end; k++) {
        let f = f32(k) / LENGTHS;
        at += vec2<f32>(sin(turn), cos(turn)) * step_;
        let wave = 0.11 * sin(t * 1.15 - f * 5.5 + s.b.w * 3.0);
        turn += curl * (0.004 + 0.50 * f * f * f) + wave * (0.25 + f);
    }
    let along = f32(end) / LENGTHS;
    let thick = tall * (0.074 * pow(1.0 - along, 0.75) + 0.004);
    let q = at + vec2<f32>(cos(turn), -sin(turn)) * c.x * thick;
    return BitVarying(on_glass(s.a.xy + q * s.a.z), index, vec2<f32>(c.x * curl, along), vec4<f32>(0.0));
}

// It: slick and mottled, suckers pale along the inside of its curl.
@fragment
fn fs_sight_arm(in: BitVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let q = (level(spot(in.position.xy)) - s.a.xy) / s.a.z;
    let w = u.frame.w / s.a.z;
    let tall = s.b.x;
    let foam = mix(u.horizon.rgb, u.cloud_lit.rgb, 0.6) * 1.15;
    if (in.look.x < 0.0) {
        // White water round its foot, thrown up as it heaves.
        let churn = wave_tile(q / tall * vec2<f32>(0.6, 0.9) + vec2<f32>(s.b.w, -s.b.z * 0.05)).w;
        let o = vec2<f32>(in.at.x, select(in.at.y * 1.0, in.at.y * 2.2, in.at.y < 0.0));
        let boil = smoothstep(1.0, 0.15, length(o)) * smoothstep(0.16, 0.46, churn) * smoothstep(0.0, 0.25, s.b.y);
        return paint(foam, boil, s.a.w * 0.6);
    }
    let side = in.at.x;
    let along = in.at.y;
    let thick = tall * (0.074 * pow(1.0 - along, 0.75) + 0.004);
    let shown = clamp((1.0 - abs(side)) * thick / w, 0.0, 1.0) * smoothstep(-w, w, q.y);
    let round_ = sqrt(max(1.0 - side * side, 0.0));
    let skin_ = wave_tile(vec2<f32>(along * 1.9, side * 0.10) + s.b.w);
    let mottle = smoothstep(0.2, 0.6, skin_.w);
    let skin = mix(vec3<f32>(0.10, 0.028, 0.045), vec3<f32>(0.34, 0.085, 0.075), mottle);
    let day = u.cloud_lit.rgb + vec3<f32>(0.012, 0.014, 0.018);
    // Dark beneath, against the sky.
    var colour = skin * day * (0.12 + 0.88 * round_ * clamp(0.62 - side * 0.45, 0.0, 1.0));
    // Wet: a sheen along its outside, broken by its skin.
    let sheen = (side + 0.42) / 0.13;
    colour += day * 0.42 * exp(-sheen * sheen) * (0.25 + 0.9 * skin_.z);
    // Its suckers, in two rows, smaller towards the tip.
    let row = select(0.0, 0.5, side > 0.62);
    let cup = length(vec2<f32>((fract(along * 30.0 + row) - 0.5) * 1.05, (side - select(0.42, 0.80, side > 0.62)) / 0.40));
    let rim = smoothstep(0.46, 0.36, cup) * step(0.2, side);
    colour = mix(colour, vec3<f32>(0.78, 0.50, 0.42) * day * (0.35 + 0.65 * smoothstep(0.12, 0.26, cup)), rim * 0.85);
    return paint(colour, shown, s.a.w * 0.35);
}

// A fireball (`a`: where it comes in and where it ends on the level glass;
// `b`: seconds, how long it burns, a seed, the horizon's height there; `c`:
// where it is now, how far along, how bright it flares): a
// blue-green head, a trail that lingers and drifts, its
// flares lighting the sky and laying a path on the sea. Only light.
@fragment
fn fs_sight_fireball(in: SightVarying) -> @location(0) vec4<f32> {
    let s = u.shapes[in.index];
    let p = level(spot(in.position.xy));
    let t = s.b.x;
    let head = s.c.xy;
    let g = s.c.z;
    let flare = s.c.w;
    let o = p - head;
    let r = length(o);
    let sea = p.y < s.b.w;
    if (sea) {
        let near = s.b.w - p.y;
        let w = glimmer(spot(in.position.xy));
        let x = (p.x - head.x + w.x * 0.35) / (0.05 + near * 0.35);
        let light = (exp(-x * x) * exp(-near * 2.4) * 1.7 + 0.07) * (0.06 + 1.2 * w.z * w.z);
        return vec4<f32>(vec3<f32>(0.55, 0.95, 0.9) * light * flare * 0.9, 0.0);
    }
    let path = s.a.zw - s.a.xy;
    let long = length(path);
    let way = path / long;
    let across = o.x * way.y - o.y * way.x;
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
    // Bright enough to glow through a cloud.
    let clear = mix(0.15, 1.0, beyond(ray(spot(in.position.xy))));
    return vec4<f32>(light * clear, 0.0);
}
