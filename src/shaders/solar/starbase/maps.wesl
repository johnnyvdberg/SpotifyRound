// A starbase's maps, painted once (`bake::bake_base`): the face of the
// megastructure's dish, about the mouth: rings of plating in panels, rows
// of lit windows along the rings, a lit bay here and there, and bands of
// light; and the metals the base is built of, photographs written in from
// outside (`bake::write_metals`). `surface.wesl` reads them.

import package::solar::noise::TAU;
import package::solar::frame::hash_cell;
import package::solar::encounter::CraterBake;

@group(2) @binding(4) var base_maps: texture_2d_array<f32>;
@group(2) @binding(5) var base_sampler: sampler;

// Texels across a map and down it (`bake::BASE_WIDTH`, `BASE_HEIGHT`).
const MAP_WIDTH: f32 = 2048.0;
const MAP_HEIGHT: f32 = 1024.0;
// The layers.
const SURFACE_LAYER: i32 = 0;
const METAL_LAYER: i32 = 1;
// The side of the dish's map, metres, about the mouth.
const SURFACE_SIDE: f32 = 64000.0;

// The face of the megastructure's dish at texel `x`: rings of plating,
// each cut into panels, a shade each, seams between; rows of windows
// along the rings, some lit; a panel here and there a lit bay; and bands
// of light round the entrance and inside the rim. Alpha: its own light.
fn surface_texel(x: vec2<f32>) -> vec4<f32> {
    let m = (x / vec2<f32>(MAP_WIDTH, MAP_HEIGHT) - 0.5) * SURFACE_SIDE;
    let r = length(m);
    let a = atan2(m.y, m.x) / TAU + 0.5;
    let ring = r / 1400.0;
    let ri = floor(ring);
    let rf = ring - ri;
    // More panels to a ring the further out, so they stay much of a size.
    let panels = 6.0 + 3.0 * ri;
    let sector = a * panels + hash_cell(vec3<f32>(ri, 3.0, 81.0));
    let si = floor(sector);
    let sf = sector - si;
    let h = hash_cell(vec3<f32>(ri, si - floor(si / panels) * panels, 83.0));
    let seam = max(1.0 - smoothstep(0.0, 0.035, min(rf, 1.0 - rf)), 1.0 - smoothstep(0.0, 0.012, min(sf, 1.0 - sf)));
    var colour = vec3<f32>(0.075, 0.085, 0.11) * (0.7 + 0.6 * h) * (1.0 - 0.6 * seam);
    // Rows of windows: five to a ring, a dash every ninety metres round.
    let row = rf * 5.0;
    let dash = floor(a * TAU * r / 90.0);
    let lit = step(hash_cell(vec3<f32>(dash, floor(row) + ri * 5.0, 85.0)), 0.08 + 0.34 * step(0.45, h))
        * step(abs(fract(row) - 0.5), 0.14) * step(0.3, h);
    // A bay: the middle of a panel, lit.
    let bay = step(0.93, h) * step(abs(rf - 0.5), 0.28) * step(abs(sf - 0.5), 0.3);
    let glow = max(1.0 - smoothstep(0.0, 70.0, abs(r - 5200.0)), 1.0 - smoothstep(0.0, 90.0, abs(r - 30800.0)));
    colour = mix(colour, vec3<f32>(0.9, 0.7, 0.4), bay * 0.5);
    return vec4<f32>(colour, clamp(max(max(lit * 0.8, bay), glow), 0.0, 1.0) * step(r, 32000.0));
}

// The full-size level of the dish's layer, the metals' left to be written
// over; the coarser levels are each the mean of the one above
// (`bake::bake_sized`).
override BASE_LAYER: i32 = 0;
@fragment
fn fs_bake_base(in: CraterBake) -> @location(0) vec4<f32> {
    if (BASE_LAYER == METAL_LAYER) {
        return vec4<f32>(0.0);
    }
    let c = surface_texel(in.position.xy);
    // Colour stored halved: its lights are brighter than white.
    return vec4<f32>(c.rgb * 0.5, c.a);
}
