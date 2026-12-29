// A starbase as the frame draws it (`solar/starbase`), in the base's own
// frame, metres: the mouth at the origin, +z in down the entrance, the
// airlock and the habitat to the bay, +y up, +x right; above the mouth
// (z < 0) the megastructure round it. What every part of it shares: its
// depth and its haze.
//
// Its meshes are families 6 and on of the models (`surface.wesl`,
// `habitat.wesl`). Rows `EV_BASE..+3`: whether it is drawn (1 over the body
// it stands on, 2 alone), seconds into the visit, its seed and the bay's
// green once serviced; where the arc light is and how bright; one unused;
// the way to the star, and the depth's reach.

import package::solar::frame::params;
import constants::{EV_BASE, EV_SHIP};

// Drawn over the moon-sized body it stands on (whose depth is its place in
// the bodies' order, not a distance): in front of every body.
fn base_over() -> bool {
    let mode = params.ev[EV_BASE].x;
    return mode > 0.5 && mode < 1.5;
}

// The share of the depth range its meshes and lights are drawn in: all of
// it, or, over the body, what lies in front of the nearest body's rank.
fn base_depth() -> f32 {
    return select(1.0, 0.9 / (params.frame.w + 1.0), base_over());
}

// How far the depth resolves well, metres: a view `z` away is at
// `z / (z + reach)` of the range. A few hundred metres inside, kilometres
// above the city.
fn base_reach() -> f32 {
    return select(400.0, params.ev[EV_BASE + 3].w, params.ev[EV_BASE].x > 0.5);
}

// The haze between the camera and `p` on the base's surface or down its
// entrance, `distance` away: only the part of the way below the mouth
// (above it is space).
const TUNNEL_FOG: vec3<f32> = vec3<f32>(0.012, 0.014, 0.024);
fn base_fog(colour: vec3<f32>, distance: f32, p: vec3<f32>) -> vec3<f32> {
    let oz = min(params.ev[EV_SHIP].z, 0.0);
    let through = distance * clamp(p.z / (p.z - oz + 1e-3), 0.0, 1.0);
    return mix(colour, TUNNEL_FOG, through / (through + 1500.0));
}

// The air inside, from the airlock's doors on: kilometres of dusk, which the
// habitat's far side fades into (and the clear, `frame.rs`).
const BASE_HAZE: vec3<f32> = vec3<f32>(0.045, 0.05, 0.068);
fn base_haze(colour: vec3<f32>, distance: f32) -> vec3<f32> {
    return mix(colour, BASE_HAZE, (1.0 - exp(-distance / 2600.0)) * 0.92);
}
