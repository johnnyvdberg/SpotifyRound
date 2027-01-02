// The porthole's clouds (`fs_bake_clouds`), volumes the light is followed
// through: baked once a stop into the strip that the heavens are drawn from
// (`fs_heavens`), so a frame pays nothing for them.
//
// Lengths are in heights of the low clouds' base over the sea, x to the
// right, y up, z out; the bearings are the drifting clouds' own.

// The noise they are made of: a cube of 64 texels a side that repeats, its
// slices side by side, 8 by 8, each with a border of a texel (`fs_bake_puffs`).
// Red and green: rounded heaps, of three sizes, in this slice and the next;
// blue and alpha: smooth wisps, likewise.
const SLICE: f32 = 64.0;
const SLICES_ACROSS: f32 = 8.0;
const PERIOD: f32 = 62.0;

// Three random numbers, 0..1, for a corner of a lattice that repeats every `n`.
fn scattered(at: vec3<i32>, n: i32) -> vec3<f32> {
    let w = vec3<u32>(((at % n) + n) % n) + vec3<u32>(u32(n) * 131u);
    var v = w * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3<u32>(16u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return vec3<f32>(v >> vec3<u32>(8u)) / 16777216.0;
}

// Rounded heaps, `n` across the cube: 1 at a heap's middle, 0 between them.
fn heaped(p: vec3<f32>, n: i32) -> f32 {
    let q = p * f32(n);
    let c = vec3<i32>(floor(q));
    let f = fract(q);
    var best = 4.0;
    for (var z = -1; z <= 1; z++) {
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                let g = vec3<i32>(x, y, z);
                let r = vec3<f32>(g) + scattered(c + g, n) - f;
                best = min(best, dot(r, r));
            }
        }
    }
    return 1.0 - min(sqrt(best), 1.0);
}

fn wisped(p: vec3<f32>, n: i32) -> f32 {
    let q = p * f32(n);
    let c = vec3<i32>(floor(q));
    let f = fract(q);
    let w = f * f * (3.0 - 2.0 * f);
    var sum = 0.0;
    for (var k = 0; k < 8; k++) {
        let g = vec3<i32>(k & 1, (k >> 1u) & 1, k >> 2u);
        let v = mix(1.0 - w, w, vec3<f32>(g));
        sum += scattered(c + g + 7, n).x * v.x * v.y * v.z;
    }
    return sum;
}

@fragment
fn fs_bake_puffs(in: Varying) -> @location(0) vec4<f32> {
    let px = floor(in.position.xy);
    let slice = floor(px / SLICE);
    let xy = (px - slice * SLICE - 0.5) / PERIOD;
    let k = slice.x + slice.y * SLICES_ACROSS;
    var out: vec4<f32>;
    for (var i = 0; i < 2; i++) {
        let p = vec3<f32>(xy, (k + f32(i)) / (SLICES_ACROSS * SLICES_ACROSS));
        out[i] = 0.62 * heaped(p, 4) + 0.26 * heaped(p, 8) + 0.12 * heaped(p, 16);
        out[i + 2] = 0.55 * wisped(p, 4) + 0.3 * wisped(p, 8) + 0.15 * wisped(p, 16);
    }
    return out;
}

// The heaps and the wisps at `p`, in cubes. (The wave tile's binding holds
// them while the clouds are baked.)
fn puffs(p: vec3<f32>) -> vec2<f32> {
    let z = fract(p.z) * SLICES_ACROSS * SLICES_ACROSS;
    let k = floor(z);
    let row = floor(k / SLICES_ACROSS);
    let corner = vec2<f32>(k - row * SLICES_ACROSS, row) * SLICE + 1.0;
    let at = (corner + fract(p.xy) * PERIOD) / (SLICE * SLICES_ACROSS);
    let s = textureSampleLevel(waves, baked_sampler, at, 0.0);
    return mix(s.xz, s.yw, z - k);
}

// A kind of low cloud: how much of the sky it covers; how tall it grows; how
// wide its heaps are; how much of it the heaps carve away and how fine;
// how far its base hangs down in swellings; how much light it stops; and how
// it is drawn out across the view and along it.
struct Form {
    cover: f32,
    tall: f32,
    wide: f32,
    carved: f32,
    hangs: f32,
    thick: f32,
    drawn: vec2<f32>,
    // And over it, how much there is of high wisps and high puffs.
    high: vec2<f32>,
    // How wispy it is: 0 rounded heaps, 1 none.
    wispy: f32,
    // How soft its faces are: the density they gain over a height.
    firm: f32,
};

fn form(kind: i32) -> Form {
    switch (kind) {
        // Fair
        case 0: { return Form(0.27, 0.42, 1.0, 0.55, 0.0, 16.0, vec2<f32>(1.0, 1.0), vec2<f32>(0.3, 0.0), 0.25, 3.2); }
        // Towers
        case 1: { return Form(0.25, 1.3, 1.7, 0.6, 0.0, 14.0, vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 0.0), 0.15, 3.4); }
        // Streets
        case 2: { return Form(0.3, 0.4, 0.9, 0.55, 0.0, 16.0, vec2<f32>(1.0, 0.35), vec2<f32>(0.2, 0.0), 0.3, 3.0); }
        // Cirrus
        case 3: { return Form(0.0, 0.3, 1.0, 0.6, 0.0, 14.0, vec2<f32>(1.0, 1.0), vec2<f32>(1.0, 0.0), 0.3, 3.0); }
        // Mackerel
        case 4: { return Form(0.0, 0.3, 1.0, 0.6, 0.0, 14.0, vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0), 0.3, 3.0); }
        // Bands
        case 5: { return Form(0.3, 0.22, 1.3, 0.35, 0.0, 12.0, vec2<f32>(0.25, 1.2), vec2<f32>(0.4, 0.0), 0.5, 2.6); }
        // Lenses
        case 6: { return Form(0.24, 0.3, 1.9, 0.06, 0.0, 14.0, vec2<f32>(0.5, 1.1), vec2<f32>(0.35, 0.0), 0.2, 3.0); }
        // Few
        case 7: { return Form(0.1, 0.25, 0.8, 0.6, 0.0, 12.0, vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 0.0), 0.35, 2.6); }
        // Rolls
        case 8: { return Form(1.0, 0.5, 1.3, 0.4, 0.8, 14.0, vec2<f32>(0.6, 1.0), vec2<f32>(0.0, 0.0), 0.75, 1.8); }
        // Storm
        case 9: { return Form(1.0, 0.8, 1.9, 0.55, 0.9, 14.0, vec2<f32>(0.8, 1.0), vec2<f32>(0.0, 0.0), 0.6, 2.0); }
        // Mammatus
        case 10: { return Form(1.0, 0.6, 1.0, 0.1, 1.0, 16.0, vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 0.0), 0.12, 2.4); }
        // Scud
        case 11: { return Form(1.0, 0.7, 1.1, 0.8, 0.9, 12.0, vec2<f32>(0.4, 1.0), vec2<f32>(0.0, 0.0), 0.9, 1.7); }
        // The thunderhead's
        // Clear
        case 13: { return Form(0.0, 0.3, 1.0, 0.6, 0.0, 14.0, vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 0.0), 0.0, 3.0); }
        default: { return Form(0.14, 0.3, 0.9, 0.55, 0.0, 15.0, vec2<f32>(1.0, 1.0), vec2<f32>(0.3, 0.0), 0.3, 3.0); }
    }
}

// What says where the low clouds stand at `p`, and how high: heaps of their
// own size.
fn standing(p: vec3<f32>, f: Form) -> vec2<f32> {
    let g = p.xz * f.drawn / f.wide + u.bake_seed.xy;
    return puffs(vec3<f32>(g * 0.23, u.bake_seed.w));
}

// How much cloud there is at `p`, 0..1, `near` from `standing` there or close
// by, in a part of the sky as full of it as `field`; without its finest heaps
// unless `fine`.
fn low_cloud(p: vec3<f32>, f: Form, near: vec2<f32>, field: f32, fine: bool) -> f32 {
    let here = 0.6 * near.y + 0.25 * near.x + 0.35 * field;
    let much = clamp((here - mix(0.86, 0.2, f.cover)) / 0.24, 0.0, 1.0);
    if (much <= 0.0) {
        return 0.0;
    }
    let q = p * vec3<f32>(0.55 * f.drawn.x, 0.55, 0.55 * f.drawn.y) / min(f.wide, 1.4);
    let grown = puffs(q + vec3<f32>(u.bake_seed.xy, 0.0) * 0.1);
    // (The wisps' middle and spread brought to the heaps'.)
    let heap = mix(grown.x, 1.6 * grown.y - 0.35, f.wispy);
    // Its base, flat or hanging, and its top.
    let y = (p.y - 1.0) / f.tall;
    let base = f.hangs * (0.95 - 1.1 * heap - 0.7 * near.y);
    var body = min(sqrt(much) - y, (y - base) * 5.0 * f.tall) - f.carved * (0.62 - heap);
    // The finest only where they show, at its edge.
    if (fine && abs(body - 0.1) < 0.35) {
        let small = puffs(q * 3.3 + 0.21);
        body -= f.carved * 0.42 * (0.5 - mix(small.x, small.y, f.wispy));
    }
    return smoothstep(0.0, 1.0, body * f.firm);
}

// How much light `depth` of cloud lets through: less straight on than after
// many turns in it, which leaves its depths a glow.
fn let_through(depth: f32) -> f32 {
    return max(exp(-depth), 0.55 * exp(-0.22 * depth));
}

// Where the clouds are lit from: the light's own bearing, but higher and more
// from the viewer's side than it is, or their faces were all in shadow.
fn lit_from() -> vec3<f32> {
    let s = u.cloud_sun.xyz;
    return normalize(vec3<f32>(s.x, max(s.y, 0.0) + 0.45, s.z * 0.25));
}

// What a ray has met: its cover, the light it scatters from the lamp and
// from the sky, and how thin it is, for the lamp behind.
struct Met {
    left: f32,
    lamp: f32,
    sky: f32,
    depth: f32,
};

fn meet(m: Met, much: f32, lamp: f32, sky: f32) -> Met {
    let stops = 1.0 - exp(-much);
    return Met(m.left * (1.0 - stops), m.lamp + m.left * stops * lamp, m.sky + m.left * stops * sky, m.depth + much);
}

fn met(m: Met) -> vec4<f32> {
    let cover = 1.0 - m.left;
    let k = 1.0 / max(cover, 1e-3);
    return vec4<f32>(cover, m.lamp * k, m.sky * k, exp(-0.45 * m.depth));
}

// A grain that hides the steps' edges, the same for a texel every time.
fn grain(px: vec2<f32>) -> f32 {
    return fract(52.982918 * fract(dot(px, vec2<f32>(0.06711056, 0.00583715))));
}

fn low_clouds(d: vec3<f32>, f: Form, start: f32) -> Met {
    var m = Met(1.0, 0.0, 0.0, 0.0);
    if (f.cover <= 0.0) {
        return m;
    }
    let up = max(d.y, 0.008);
    let ray = vec3<f32>(d.x, up, d.z) / up;
    let bottom = 1.0 - f.hangs * f.tall * 0.55;
    let high = 1.0 + f.tall * 1.1;
    let steps = select(22.0, 28.0, f.tall > 1.0);
    let dy = (high - bottom) / steps;
    let light = lit_from();
    let middle = ray.xz * f.drawn / f.wide + u.bake_seed.xy;
    let field = puffs(vec3<f32>(middle * 0.052, u.bake_seed.w + 0.37)).y;
    var depth = 0.0;
    // Lower than this they are all haze, and drawn out too far to follow.
    let near = smoothstep(0.008, 0.035, d.y);
    if (near <= 0.0) {
        return m;
    }
    // Long steps through clear air; come upon a cloud, back by one, and
    // short ones until some way out of it.
    // (Longer far off, where what they would find is small.)
    let short = min(dy, 0.17 * (1.0 / length(ray) + 0.06) / f.firm);
    var y = bottom + start * dy;
    var inside = 0;
    var lit = 0;
    for (var i = 0; i < 50; i++) {
        if (y > high) {
            break;
        }
        let p = ray * y;
        let stands = standing(p, f);
        let much = low_cloud(p, f, stands, field, true);
        if (much <= 0.0) {
            inside = max(inside - 1, 0);
            y += select(dy, short, inside > 0);
            continue;
        }
        if (inside == 0) {
            inside = 3;
            y -= dy - short;
            continue;
        }
        inside = 3;
        let rise = (y - 1.0) / f.tall;
        var lamp = 0.0;
        var sky = 0.0;
        if (f.hangs <= 0.0) {
            // The cloud between here and the lamp, every other step; far into
            // it, as before.
            if (m.left > 0.35 && (lit & 1) == 0) {
                depth = 0.1 * low_cloud(p + light * 0.07, f, stands, field, false)
                    + 0.22 * low_cloud(p + light * 0.22, f, stands, field, false)
                    + 0.45 * low_cloud(p + light * 0.6, f, stands, field, false);
            }
            lit++;
            lamp = let_through(depth * f.thick * 0.9);
            sky = mix(0.55, 1.05, clamp(rise, 0.0, 1.0)) * (0.55 + 0.45 * exp(-0.45 * depth * f.thick));
        } else {
            // From under it: the swellings that hang lowest catch the light
            // off the sea, the clefts between them lie dark; and here and
            // there it is thin enough to glow.
            let cleft = clamp((rise + 0.45 * f.hangs) / (0.75 * f.hangs), 0.0, 1.0);
            sky = mix(1.2, 0.42, cleft);
            lamp = mix(0.42, 0.02, cleft) * smoothstep(0.75, 0.3, field);
        }
        m = meet(m, much * near * f.thick * short * length(ray), lamp, sky);
        if (m.left < 0.05) {
            m.left = 0.0;
            break;
        }
        y += short;
    }
    return m;
}

// The high clouds, thin enough to be a sheet: wisps drawn out by the wind and
// fields of small puffs.
fn high_clouds(d: vec3<f32>, f: Form) -> Met {
    var m = Met(1.0, 0.0, 0.0, 0.0);
    let up = max(d.y, 0.03);
    let far = smoothstep(0.03, 0.12, d.y);
    if (f.high.x > 0.0) {
        let g = d.xz / up * 1.6 + u.bake_seed.xy;
        // Combed across the sky one way, bent a little.
        let bend = puffs(vec3<f32>(g * 0.021, 0.1)).y - 0.5;
        let q = vec2<f32>(0.9 * g.x + 0.43 * g.y, 0.9 * g.y - 0.43 * g.x + 2.2 * bend);
        let strands = puffs(vec3<f32>(q * vec2<f32>(0.045, 0.21), 0.3)).y;
        let fine = puffs(vec3<f32>(q * vec2<f32>(0.11, 0.9) + 0.3, 0.6)).y;
        let field = puffs(vec3<f32>(g * 0.05, 0.8)).y;
        let there = smoothstep(0.42, 0.68, field * 0.6 + strands * 0.45);
        let much = there * smoothstep(0.3, 0.75, strands * 0.45 + fine * 0.6) * f.high.x * far;
        m = meet(m, 1.1 * much, 0.86, 0.5);
    }
    if (f.high.y > 0.0) {
        let g = d.xz / up * 1.9 + u.bake_seed.xy;
        let wave = puffs(vec3<f32>(g * 0.06, 0.2)).y - 0.5;
        let q = vec2<f32>(g.x + wave * 3.0, g.y * 1.35 + wave * 2.0);
        let field = puffs(vec3<f32>(g * 0.045, 0.7)).y;
        let s = lit_from();
        let at = vec3<f32>(q * 0.5, 0.45);
        let here = puffs(at).x;
        let there = puffs(at + vec3<f32>(s.xz * 0.02 + vec2<f32>(0.0, -0.012), 0.012)).x;
        let much = smoothstep(0.3, 0.62, here + (field - 0.5) * 1.3) * f.high.y * far;
        let lamp = clamp(0.8 + (here - there) * 5.0 - much * 0.12, 0.3, 1.0);
        m = meet(m, 2.4 * much, lamp, 0.62);
    }
    return m;
}

// How far `a` and `b` are from what they bound, joined smoothly over `k`.
fn joined(a: f32, b: f32, k: f32) -> f32 {
    let h = max(k - abs(a - b), 0.0) / k;
    return min(a, b) - h * h * k * 0.25;
}

fn egg(p: vec3<f32>, r: vec3<f32>) -> f32 {
    let k = length(p / r);
    return (k - 1.0) * min(r.x, min(r.y, r.z)) * mix(1.0, 1.6, clamp(k - 1.0, 0.0, 1.0));
}

// The thunderhead: how far `p` is outside it (x its bearing from its middle,
// y the sine of elevation, z in depth); and how much of it there is smooth
// anvil. A tower of heaped domes leaning downwind, smaller ones round its
// foot, and spread from its top the anvil.
fn thunderhead_at(p: vec3<f32>) -> vec2<f32> {
    let s = u.bake_seed;
    let lean = 0.22 * p.y;
    let q = vec3<f32>(p.x - lean, p.y, p.z);
    // The tower, wider at the foot and again below the anvil.
    let r = 0.088 + 0.03 * smoothstep(0.1, 0.0, p.y) + 0.05 * smoothstep(0.17, 0.31, p.y);
    var tower = max(length(q.xz) - r, p.y - 0.31);
    tower = joined(tower, egg(q - vec3<f32>(-0.035, 0.17, -0.05), vec3<f32>(0.085, 0.075, 0.085)), 0.04);
    tower = joined(tower, egg(q - vec3<f32>(0.06, 0.1, -0.06), vec3<f32>(0.08, 0.08, 0.08)), 0.04);
    // Its neighbours, building.
    let a = 0.6 + 0.4 * fract(s.x * 3.7);
    let b = 0.6 + 0.4 * fract(s.y * 5.3);
    tower = joined(tower, egg(p - vec3<f32>(-0.17, 0.02, -0.03), vec3<f32>(0.085, 0.13 * a, 0.08)), 0.03);
    tower = joined(tower, egg(p - vec3<f32>(-0.28, 0.0, 0.0), vec3<f32>(0.075, 0.085 * b, 0.07)), 0.03);
    tower = joined(tower, egg(p - vec3<f32>(0.2, 0.0, 0.02), vec3<f32>(0.1, 0.1 * b, 0.08)), 0.03);
    // The anvil, and the dome its updraught pushes through it.
    let ax = p.x - 0.16;
    // Its rim runs out further here than there.
    let rim = 0.75 + 0.6 * puffs(vec3<f32>(p.z * 1.1, p.x * 0.5, 0.4) + vec3<f32>(s.yx, 0.0)).y;
    let flat_ = vec3<f32>(ax / (rim * select(0.3, 0.5, ax > 0.0)), (p.y - 0.318 - 0.12 * ax * ax) / 0.034, p.z / 0.3);
    let anvil = (length(flat_) - 1.0) * 0.034 * (1.0 + 2.0 * clamp(length(flat_) - 1.0, 0.0, 1.0));
    tower = joined(tower, egg(q - vec3<f32>(0.0, 0.34, 0.0), vec3<f32>(0.1, 0.055, 0.1)), 0.04);
    return vec2<f32>(joined(tower, anvil, 0.05), smoothstep(-0.02, 0.05, tower - anvil));
}

// How much cloud there is at `p`, `at` from `thunderhead_at`.
fn thunder(p: vec3<f32>, at: vec2<f32>, fine: bool) -> f32 {
    if (at.x > 0.05) {
        return 0.0;
    }
    let s = vec3<f32>(u.bake_seed.xy, 0.0);
    let heap = puffs(p * 2.7 + s).x;
    var out = at.x + mix(0.085, 0.0, at.y) * (0.52 - heap);
    if (fine) {
        out += mix(0.034, 0.0, at.y) * (0.5 - puffs(p * 8.5 + s).x);
        if (at.y > 0.0) {
            // The anvil is ice: drawn out into fibres.
            let fibres = puffs(vec3<f32>(p.x * 0.9, p.z * 3.0, p.y * 5.0) + s).y;
            let tufts = puffs(p * vec3<f32>(3.0, 7.0, 3.0) + s).x;
            out += at.y * (0.11 * (0.52 - fibres) + 0.035 * (0.5 - tufts));
        }
    }
    return smoothstep(0.0, mix(0.024, 0.06, at.y), -out);
}

fn thunderhead(d: vec2<f32>, start: f32) -> Met {
    var m = Met(1.0, 0.0, 0.0, 0.0);
    var off = d.x - u.bake_seed.z;
    off -= 6.2831853 * round(off / 6.2831853);
    if (abs(off - 0.1) > 0.8 || d.y > 0.68) {
        return m;
    }
    let s = u.cloud_sun.xyz;
    let c = cos(u.bake_seed.z);
    let n = sin(u.bake_seed.z);
    // The lamp as seen from there.
    let light = normalize(vec3<f32>(s.x * c - s.z * n, max(s.y, 0.0) + 0.35, (s.z * c + s.x * n) * 0.25 - 0.35));
    var z = -0.34 + 0.012 * start;
    for (var i = 0; i < 56; i++) {
        // Drawn up to its height: well up the view.
        let p = vec3<f32>(off / 1.12, d.y / 1.27, z);
        let at = thunderhead_at(p);
        let much = thunder(p, at, true);
        if (much > 0.0) {
            var depth = 0.0;
            var reach = 0.012;
            for (var k = 0; k < 4; k++) {
                let q = p + light * reach;
                depth += thunder(q, thunderhead_at(q), false) * reach;
                reach *= 2.1;
            }
            let lamp = let_through(depth * 34.0);
            let sky = mix(0.4, 1.0, clamp(d.y * 3.0, 0.0, 1.0)) * (0.6 + 0.4 * exp(-10.0 * depth));
            m = meet(m, much * mix(130.0, 40.0, at.y) * 0.012, lamp, sky);
            if (m.left < 0.02) {
                m.left = 0.0;
                break;
            }
        }
        z += max(0.012, (at.x - 0.05) * 0.8);
        if (z > 0.34) {
            break;
        }
    }
    return m;
}

// `b` behind `a`.
fn behind(a: Met, b: Met) -> Met {
    return Met(a.left * b.left, a.lamp + a.left * b.lamp, a.sky + a.left * b.sky, a.depth + b.depth);
}

// The cloud strip, once a stop, a slice a frame: how much cloud covers a
// texel, how it is lit by the lamp and by the sky, and how thin it is.
@fragment
fn fs_bake_clouds(in: Varying) -> @location(0) vec4<f32> {
    let px = in.position.xy + vec2<f32>(u.scene_look.x, -u.bake.z);
    let az = u.bake.x + (px.x / BAKE_SIZE.x - 0.5) / u.strip.y;
    let e = max(1.0 - px.y / STRIP_ROWS, 0.0) / u.strip.z;
    let flat_ = sqrt(1.0 - e * e);
    let d = vec3<f32>(sin(az) * flat_, e, cos(az) * flat_);
    let kind = i32(u.bake.y + 0.5);
    let f = form(kind);
    let start = 0.5 + 0.5 * (grain(px) - 0.5);
    var m = low_clouds(d, f, start);
    if (kind == 12) {
        m = behind(m, thunderhead(vec2<f32>(az, e), start));
    }
    return met(behind(m, high_clouds(d, f)));
}
