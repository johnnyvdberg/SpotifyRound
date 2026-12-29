// The habitat's surfaces (`starbase::mesh::habitat`, `models::BASE_HABITAT`):
// the city on the inside of its cylinder, buildings, roofs, streets and
// parks, the troughs of light between its bands, and its end walls.

import package::solar::noise::{PI, TAU};
import package::solar::frame::{hash_cell, smoothstep01};
import package::solar::encounter::{ModelIn, ModelOut, ev_ship, ev_t};
import package::solar::starbase::common::{BASE_HAZE, base_haze};
import package::solar::starbase::surface::orbit_band;
import constants::{
    BASE_BLOCK_ALONG, BASE_BLOCK_ROUND, BASE_HAB_END, BASE_HAB_RADIUS, BASE_HAB_START,
    BASE_STREET_ALONG, BASE_STREET_ROUND, BASE_TROUGH,
};

// The light troughs' colour and strength, and the angles round the axis
// they lie at (between the city's three bands, the first below the way in).
const HAB_SUN: vec3<f32> = vec3<f32>(1.0, 0.8, 0.6);
const HAB_SUN_POWER: f32 = 1.5;
fn trough_dir(k: i32) -> vec2<f32> {
    let a = -PI / 6.0 + f32(k) * TAU / 3.0;
    return vec2<f32>(cos(a), sin(a));
}

// The light in the habitat at `p` facing `n`: its three troughs, each a
// line of light along the far wall, and what the lit city round throws
// back.
fn hab_light(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let axis = -vec3<f32>(p.xy, 0.0) / max(length(p.xy), 1.0);
    let rr = f32(BASE_HAB_RADIUS);
    var sun = 0.0;
    for (var k = 0; k < 3; k++) {
        let at = trough_dir(k) * rr;
        let d = at - p.xy;
        let dist = max(length(d), 1.0);
        let l = d / dist;
        let receive = max(dot(n.xy, l), 0.0);
        let emit = max(dot(l, trough_dir(k)), 0.0);
        sun += receive * emit * 220.0 / (dist + 220.0);
    }
    // The end walls, and what faces along the habitat, take the
    // troughs' light from all along them.
    let into = select(-1.0, 1.0, p.z < 0.5 * f32(BASE_HAB_START + BASE_HAB_END));
    sun += max(n.z * into, 0.0) * 0.55;
    let bounce = vec3<f32>(0.03, 0.032, 0.04) * (0.6 + 0.4 * dot(n, axis));
    return HAB_SUN * HAB_SUN_POWER * sun + bounce;
}

// How a building of style `id` (0..255) is built: glass curtain, concrete,
// stone, banded panels, dark glass or tile; its bays and floors and the
// windows' share of them, how many are lit and how warm.
struct Build {
    albedo: vec3<f32>,
    bay: f32,
    warm: vec3<f32>,
    floor_h: f32,
    size: vec2<f32>,
    lit_share: f32,
    glassy: f32,
};

fn hab_build(id: f32) -> Build {
    let build = i32(id) % 6;
    var albedo = vec3<f32>(0.1, 0.11, 0.13);
    var bay = 3.0;
    var floor_h = 3.8;
    var size = vec2<f32>(0.86, 0.72);
    var lit_share = 0.28;
    var glassy = 1.0;
    if (build == 4) {
        // Dark mirror glass between fins.
        albedo = vec3<f32>(0.05, 0.06, 0.07);
        bay = 1.6;
        floor_h = 4.2;
        size = vec2<f32>(0.78, 0.94);
        lit_share = 0.16;
        glassy = 2.2;
    } else if (build == 5) {
        // Coloured tile: terracotta, teal, ochre or white.
        let pick = i32(id * 0.37) % 4;
        albedo = select(select(vec3<f32>(0.5, 0.25, 0.16), vec3<f32>(0.14, 0.3, 0.31), pick == 1), select(vec3<f32>(0.5, 0.4, 0.2), vec3<f32>(0.58, 0.58, 0.55), pick == 3), pick > 1);
        bay = 3.3;
        size = vec2<f32>(0.4, 0.46);
        lit_share = 0.45;
    } else if (build == 1) {
        albedo = vec3<f32>(0.36, 0.36, 0.35);
        bay = 4.2;
        size = vec2<f32>(0.42, 0.5);
        lit_share = 0.42;
    } else if (build == 2) {
        albedo = vec3<f32>(0.3, 0.24, 0.2);
        bay = 3.6;
        floor_h = 3.5;
        size = vec2<f32>(0.5, 0.55);
        lit_share = 0.5;
    } else if (build == 3) {
        albedo = vec3<f32>(0.46, 0.48, 0.52);
        bay = 2.0;
        floor_h = 4.0;
        size = vec2<f32>(1.0, 0.38);
        lit_share = 0.34;
    }
    // Every building its own: wider or narrower bays, taller floors, its
    // own shade of its build, busier or emptier.
    let r1 = fract(id * 0.6180);
    let r2 = fract(id * 0.7549 + 0.3);
    let r3 = fract(id * 0.5698 + 0.7);
    bay *= 0.8 + 0.45 * r1;
    floor_h *= 0.9 + 0.25 * r2;
    size.y = min(size.y * (0.85 + 0.3 * r3), 0.95);
    let tint = vec3<f32>(0.92 + 0.16 * r1, 0.92 + 0.16 * r2, 0.92 + 0.16 * r3);
    albedo *= tint * (0.75 + 0.5 * r3);
    lit_share *= 0.35 + 1.3 * fract(id * 0.4142 + 0.1);
    let warm = mix(vec3<f32>(1.0, 0.7, 0.4), vec3<f32>(0.78, 0.88, 1.0), step(0.6, fract(id * 0.137)));
    return Build(albedo, bay, warm, floor_h, size, lit_share, glassy);
}

// Its unlit glass: the haze and the troughs' glow, more at a `glance`.
fn hab_glass(light: vec3<f32>, glance: f32, glassy: f32) -> vec3<f32> {
    return vec3<f32>(0.03, 0.035, 0.05) * light + (BASE_HAZE * 1.4 + HAB_SUN * 0.06) * (0.15 + 0.85 * glance) * glassy;
}

// A wall of windows: `u` metres along it, `h` up, a pixel `px` metres
// across, of style `id` (`hab_build`). `light` falls on it, `v` toward the
// camera.
fn hab_facade(u: f32, h: f32, id: f32, n: vec3<f32>, v: vec3<f32>, light: vec3<f32>, px: f32) -> vec3<f32> {
    let b = hab_build(id);
    let g = vec2<f32>(u / b.bay, h / b.floor_h);
    let cell = floor(g);
    let f = g - cell;
    let fw = px / vec2<f32>(b.bay, b.floor_h);
    let far = smoothstep01(0.35, 1.1, max(fw.x, fw.y));
    // Every eighteenth floor plant, without windows.
    let plant = step(cell.y - floor(cell.y / 18.0) * 18.0, 0.5) * step(3.0, cell.y);
    let pane = orbit_band(f.x, b.size.x, fw.x) * orbit_band(f.y, b.size.y, fw.y) * (1.0 - plant);
    // Lit: by window, and some whole floors (offices); warmer or cooler by
    // building, each window its own shade.
    let whole = step(hash_cell(vec3<f32>(0.0, cell.y, id)), 0.12);
    let one = step(hash_cell(vec3<f32>(cell, id + 0.5)), b.lit_share);
    let shade = 0.55 + 0.6 * hash_cell(vec3<f32>(cell, id + 1.5));
    let lit = mix(max(whole, one) * shade, (b.lit_share + 0.1) * 0.85, far);
    let glance = pow(1.0 - abs(dot(v, n)), 4.0);
    let glass = hab_glass(light, glance, b.glassy);
    let window = mix(glass, b.warm * 1.3, lit);
    var colour = mix(b.albedo * light, window, pane);
    // Shopfronts along the street, and a sign over some.
    if (h < 6.0) {
        let shop = (1.0 - step(4.6, h)) * step(0.6, h);
        let open = step(hash_cell(vec3<f32>(floor(u / 9.0), 7.0, id)), 0.7);
        colour = mix(colour, vec3<f32>(1.0, 0.78, 0.5) * 0.9, shop * open * 0.9);
        let hue = fract(id * 0.071);
        let hue_light = select(select(vec3<f32>(1.0, 0.2, 0.7), vec3<f32>(0.2, 0.85, 1.0), hue > 0.4), vec3<f32>(1.0, 0.55, 0.1), hue > 0.75);
        let sign = step(4.9, h) * (1.0 - step(5.6, h)) * step(0.6, fract(id * 0.391));
        colour = mix(colour, hue_light * 1.6, sign * mix(1.0, 0.6, far));
    }
    return colour;
}

// The city's ground at `p`: streets in the blocks' grid, lamps along them
// and traffic's lights in their lanes; under the buildings and between
// them pavement; parks (style 201) and squares (202) marked out over it.
fn hab_ground(p: vec3<f32>, id: f32, light: vec3<f32>, px: f32) -> vec3<f32> {
    let t = ev_t();
    if (id > 200.5 && id < 201.5) {
        let leaf = 0.6 + 0.8 * hash_cell(vec3<f32>(floor(p / 6.0)));
        return vec3<f32>(0.05, 0.08, 0.035) * leaf * light;
    }
    let rr = f32(BASE_HAB_RADIUS);
    // Round the wall from the middle of the band below, and along.
    let a = atan2(p.y, p.x) + PI / 2.0;
    let band = TAU / 3.0;
    let s = (a - band * floor(a / band + 0.5)) * rr;
    let z = p.z - f32(BASE_HAB_START);
    let br = f32(BASE_BLOCK_ROUND);
    let ba = f32(BASE_BLOCK_ALONG);
    // How far across the nearest street of each way, metres from its middle.
    let off_round = s - br * floor(s / br + 0.5);
    let off_along = z - ba * floor(z / ba + 0.5);
    let across_round = abs(off_round);
    let across_along = abs(off_along);
    let half_r = f32(BASE_STREET_ROUND) * 0.5;
    let half_a = f32(BASE_STREET_ALONG) * 0.5;
    let edge = abs(s) > rr * PI / 3.0 - f32(BASE_TROUGH) - 46.0;
    if (edge) {
        // The parkway along the trough.
        let leaf = 0.6 + 0.8 * hash_cell(vec3<f32>(floor(p / 6.0)));
        return vec3<f32>(0.045, 0.07, 0.035) * leaf * light;
    }
    var colour = vec3<f32>(0.16, 0.16, 0.17) * light;
    if (id > 201.5) {
        let tile = step(0.94, fract(s / 6.0)) + step(0.94, fract(z / 6.0));
        colour = vec3<f32>(0.3, 0.29, 0.27) * light * (1.0 - 0.3 * min(tile, 1.0));
    }
    // A street running along the habitat (`s` across it) or round it.
    var off = off_round;
    var along = z;
    var half = half_r;
    if (across_along / half_a < across_round / half_r) {
        off = off_along;
        along = s;
        half = half_a;
    }
    let across = abs(off);
    if (across > half) {
        return colour;
    }
    var road = vec3<f32>(0.035, 0.035, 0.04) * light;
    // Lamps either side every 25 metres, sodium orange.
    let lamp_at = vec2<f32>(half - 1.5, along - 25.0 * floor(along / 25.0 + 0.5));
    let lamp_d2 = (across - lamp_at.x) * (across - lamp_at.x) + lamp_at.y * lamp_at.y;
    let glow_size = 2.2;
    let lamp_far = smoothstep01(0.8, 3.0, px);
    let lamp = mix(exp(-lamp_d2 / (2.0 * glow_size * glow_size)), 0.04, lamp_far);
    road += vec3<f32>(1.0, 0.55, 0.2) * lamp * 1.4;
    // Traffic: two lanes, coming white and going red; a car now and then
    // in each stretch of 40 metres.
    // Each side of the road its own way.
    let way = select(-1.0, 1.0, off > 0.0);
    let speed = 14.0 * way;
    let shifted = along - speed * t;
    let stretch = floor(shifted / 40.0);
    let car = step(hash_cell(vec3<f32>(stretch, way, 3.0)), 0.45);
    let in_stretch = shifted - stretch * 40.0 - 20.0;
    let car_d2 = in_stretch * in_stretch + (across - half * 0.45) * (across - half * 0.45);
    let car_glow = mix(exp(-car_d2 / 2.0) * car, 0.02, smoothstep01(0.8, 3.0, px));
    // Seen from the way in: going away shows tail lights.
    let tail = select(vec3<f32>(1.0, 0.95, 0.85), vec3<f32>(1.0, 0.12, 0.05), way > 0.0);
    road += tail * car_glow * 1.6;
    return mix(colour, road, smoothstep01(half, half - 0.6, across));
}

// By part; a building's build is its tone (`in.ao`).
@fragment
fn fs_habitat(in: ModelOut) -> @location(0) vec4<f32> {
    let p = ev_ship() - in.toward;
    let distance = length(in.toward);
    let v = in.toward / max(distance, 1e-3);
    let n = normalize(in.normal);
    let part = i32(in.part + 0.5);
    let light = in.lit.rgb;
    let px = max(length(dpdx(p)), length(dpdy(p)));
    let id = floor(in.ao * 255.0 + 0.5);
    let r = length(p.xy);
    // Square to the axis: an end wall's terraces.
    let terrace = abs(n.z) > 0.7;
    var colour = vec3<f32>(0.3, 0.31, 0.33) * light;
    if (part == 16 || part == 7) {
        // A building's wall, up from the ground toward the axis; or
        // standing out of an end wall, up away from it; or windows in the
        // wall itself, one build a terrace, concrete or dark glass in turn.
        var up = -vec3<f32>(p.xy, 0.0) / max(r, 1.0);
        var h = f32(BASE_HAB_RADIUS) - r;
        var build = id;
        if (part == 7) {
            let place = fract(floor(r / 280.0) * 0.5 + 0.25);
            build = 6.0 * floor(place * 30.0) + select(1.0, 4.0, place > 0.5);
            h = r;
        } else if (id > 204.5 && id < 249.5) {
            let near = p.z < 0.5 * f32(BASE_HAB_START + BASE_HAB_END);
            up = vec3<f32>(0.0, 0.0, select(-1.0, 1.0, near));
            h = select(f32(BASE_HAB_END) - p.z, p.z - f32(BASE_HAB_START), near);
            build = (id - 205.0) * 4.0 + 1.0;
        }
        var u = dot(p, normalize(cross(up, n) + vec3<f32>(1e-5, 0.0, 0.0)));
        if (part == 7) {
            u = atan2(p.y, p.x) * r;
            h = select(100.0 + abs(p.z - f32(BASE_HAB_START)), h, terrace);
        }
        let ground = select(0.55 + 0.45 * smoothstep01(0.0, 30.0, h), 1.0, part == 7);
        colour = hab_facade(u, h, build, n, v, light * ground, px);
    } else if (part == 17) {
        // Roofs: gravel, pale membrane, or gardens.
        let roll = fract(id * 0.731);
        var albedo = vec3<f32>(0.17, 0.17, 0.18) * (0.8 + 0.4 * hash_cell(vec3<f32>(id, 1.0, 2.0)));
        if (roll < 0.15) {
            albedo = vec3<f32>(0.06, 0.1, 0.045) * (0.7 + 0.6 * hash_cell(floor(p / 3.0)));
        } else if (roll < 0.35) {
            albedo = vec3<f32>(0.42, 0.42, 0.4);
        }
        colour = albedo * light;
    } else if (part == 18) {
        colour = hab_ground(p, id, light, px);
    } else if (part == 19) {
        // A trough: panels of light between dark mullions, along the
        // habitat, or out from the axis on the end walls.
        let round = atan2(p.y, p.x) * select(f32(BASE_HAB_RADIUS), r, terrace);
        let run = select(p.z, r, terrace);
        let grid = orbit_band(fract(run / 30.0), 0.9, px / 30.0) * orbit_band(fract(round / 22.0), 0.85, px / 22.0);
        colour = HAB_SUN * (0.25 + 2.6 * grid);
    } else if (part == 20) {
        let on = step(fract(ev_t() * 0.9 + fract(dot(p, vec3<f32>(0.013, 0.017, 0.011)))), 0.2);
        colour = vec3<f32>(2.0, 0.1, 0.05) * (0.08 + on);
    } else if (part == 11) {
        colour = vec3<f32>(1.1, 1.15, 1.25);
    } else if (part == 1) {
        colour = vec3<f32>(0.17, 0.175, 0.19) * light;
    } else if (part == 2) {
        colour = vec3<f32>(0.05, 0.05, 0.06) * light;
    }
    return vec4<f32>(base_haze(colour, distance), 1.0);
}

// ---------------------------------------------------------------------------
// The same from far off (`models::BASE_DISTANT`), where a window is a pixel
// or less: each surface's colour worked out at its vertices, and only what
// still reads from there (floors, streets, the troughs' mullions) per pixel.
// ---------------------------------------------------------------------------

// Fills `out` in for `vs_model`: `turn` a surface's colour (and a wall's
// floors' height), `look` what it shows by itself (a wall's windows, and
// how much of a floor they take up), `size` how much of a wall's length
// they do, `tone` its height, or how far round the habitat it is.
fn distant_vertex(v: ModelIn, p: vec3<f32>, given: ModelOut) -> ModelOut {
    var out = given;
    let part = i32(out.part + 0.5);
    let id = floor(out.ao * 255.0 + 0.5);
    let r = length(p.xy);
    let near = p.z < 0.5 * f32(BASE_HAB_START + BASE_HAB_END);
    let off_wall = select(f32(BASE_HAB_END) - p.z, p.z - f32(BASE_HAB_START), near);
    out.look = vec4<f32>(0.0);
    var albedo = vec3<f32>(0.3, 0.31, 0.33);
    if (part == 16) {
        let on_wall = id > 204.5 && id < 249.5;
        let b = hab_build(select(id, (id - 205.0) * 4.0 + 1.0, on_wall));
        out.tone = select(f32(BASE_HAB_RADIUS) - r, off_wall, on_wall);
        out.turn = vec4<f32>(b.albedo, b.floor_h);
        out.size = b.size.x;
        out.look = vec4<f32>(mix(hab_glass(out.lit.rgb, 0.1, b.glassy), b.warm * 1.3, (b.lit_share + 0.1) * 0.85), b.size.y);
        return out;
    } else if (part == 7) {
        out.tone = select(100.0 + abs(p.z - f32(BASE_HAB_START)), r, abs(v.normal.z) > 0.7);
        return out;
    } else if (part == 18) {
        out.tone = atan2(v.position.y, v.position.x) * f32(BASE_HAB_RADIUS);
        return out;
    } else if (part == 19) {
        let terrace = abs(v.normal.z) > 0.7;
        // Round from where `fs_habitat` counts it, so their mullions meet.
        out.tone = atan2(p.y, p.x) * select(f32(BASE_HAB_RADIUS), r, terrace);
        out.size = select(0.0, 1.0, terrace);
        return out;
    } else if (part == 17) {
        let roll = fract(id * 0.731);
        albedo = vec3<f32>(0.17, 0.17, 0.18) * (0.8 + 0.4 * hash_cell(vec3<f32>(id, 1.0, 2.0)));
        albedo = select(albedo, vec3<f32>(0.42, 0.42, 0.4), roll < 0.35);
        albedo = select(albedo, vec3<f32>(0.06, 0.1, 0.045), roll < 0.15);
    } else if (part == 20) {
        let on = step(fract(ev_t() * 0.9 + fract(dot(p, vec3<f32>(0.013, 0.017, 0.011)))), 0.2);
        out.look = vec4<f32>(vec3<f32>(2.0, 0.1, 0.05) * (0.08 + on), 0.0);
        albedo = vec3<f32>(0.0);
    } else if (part == 11) {
        out.look = vec4<f32>(1.1, 1.15, 1.25, 0.0);
        albedo = vec3<f32>(0.0);
    } else if (part == 1) {
        albedo = vec3<f32>(0.17, 0.175, 0.19);
    } else if (part == 2) {
        albedo = vec3<f32>(0.05, 0.05, 0.06);
    }
    out.turn = vec4<f32>(albedo, 0.0);
    return out;
}

// The windows of a wall far off, `h` up it, floors `floor_h` high: how much
// of it they take up here (`size` of each floor; none on the plant floors,
// as `hab_facade` has them), and how bright this floor's are, some more lit
// than others until floors are finer than a pixel.
fn distant_floors(h: f32, floor_h: f32, size: f32, id: f32, px: f32) -> vec2<f32> {
    let g = h / floor_h;
    let cell = floor(g);
    let fw = px / floor_h;
    let plant = step(cell - floor(cell / 18.0) * 18.0, 0.5) * step(3.0, cell);
    let own = fract(cell * 0.618 + id * 0.37);
    return vec2<f32>(orbit_band(g - cell, size, fw) * (1.0 - plant), mix(0.7 + 0.6 * own, 1.0, smoothstep01(0.5, 1.4, fw)));
}

@fragment
fn fs_distant(in: ModelOut) -> @location(0) vec4<f32> {
    let part = i32(in.part + 0.5);
    let light = in.lit.rgb;
    let z = ev_ship().z - in.toward.z;
    let ft = fwidth(in.tone);
    let fz = fwidth(z);
    var colour = in.turn.rgb * light + in.look.rgb;
    if (part == 16) {
        let h = in.tone;
        let floors = distant_floors(h, in.turn.w, in.look.w, in.ao * 255.0, ft);
        colour = mix(in.turn.rgb * light * (0.55 + 0.45 * smoothstep01(0.0, 30.0, h)), in.look.rgb * floors.y, floors.x * in.size);
        // Its shopfronts.
        colour = mix(vec3<f32>(0.9, 0.7, 0.45), colour, select(1.0, 0.45, h < 4.6));
    } else if (part == 18) {
        // Streets between the blocks, their lamps and traffic a glow along
        // them; the parkways by the troughs.
        let s = in.tone;
        let g = vec2<f32>(s / f32(BASE_BLOCK_ROUND), (z - f32(BASE_HAB_START)) / f32(BASE_BLOCK_ALONG));
        let off = abs(g - floor(g + 0.5)) * vec2<f32>(f32(BASE_BLOCK_ROUND), f32(BASE_BLOCK_ALONG));
        let half = vec2<f32>(f32(BASE_STREET_ROUND), f32(BASE_STREET_ALONG)) * 0.5;
        let street = clamp((half - off) / max(vec2<f32>(ft, fz), vec2<f32>(0.6)) + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
        let road = vec3<f32>(0.035, 0.035, 0.04) * light + vec3<f32>(0.088, 0.048, 0.026);
        colour = mix(vec3<f32>(0.16, 0.16, 0.17) * light, road, max(street.x, street.y));
        if (abs(s) > f32(BASE_HAB_RADIUS) * PI / 3.0 - f32(BASE_TROUGH) - 46.0) {
            colour = vec3<f32>(0.045, 0.07, 0.035) * light;
        }
    } else if (part == 19) {
        let run = select(z, length((ev_ship() - in.toward).xy), in.size > 0.5);
        let across = orbit_band(fract(run / 30.0), 0.9, max(fz, 1.5) / 30.0);
        colour = HAB_SUN * (0.25 + 2.6 * across * orbit_band(fract(in.tone / 22.0), 0.85, ft / 22.0));
    } else if (part == 7) {
        // The end wall's own windows, two builds in turn a terrace
        // (`fs_habitat`): known ahead, so worked out by the compiler.
        let ring = fract(floor(length((ev_ship() - in.toward).xy) / 280.0) * 0.5) > 0.25;
        let a = hab_build(43.0);
        let b = hab_build(136.0);
        let floor_h = select(a.floor_h, b.floor_h, ring);
        let size = select(a.size, b.size, ring);
        let glassy = select(a.glassy, b.glassy, ring);
        let warm = select(a.warm * (a.lit_share + 0.1), b.warm * (b.lit_share + 0.1), ring) * 1.1;
        let floors = distant_floors(in.tone, floor_h, size.y, 0.0, ft);
        let share = select(a.lit_share, b.lit_share, ring) * 0.85 + 0.085;
        colour = mix(select(a.albedo, b.albedo, ring) * light, (hab_glass(light, 0.1, glassy) * (1.0 - share) + warm) * floors.y, floors.x * size.x);
    }
    return vec4<f32>(base_haze(colour, length(in.toward)), 1.0);
}
