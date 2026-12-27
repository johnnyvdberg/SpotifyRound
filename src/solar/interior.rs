//! A starbase as the frame draws it (`tour::BaseScene`): the shaders' rows
//! for it, every mesh placed, and its lights, traffic and sparks.
//!
//! Everything is in the base's own frame, metres: the mouth at the origin,
//! +z in through the airlock and the habitat to the bay, +y up, +x right.
//! The encounter shaders draw in that frame as they draw a stopover's
//! (`EV_SHIP` the camera, `EV_X..EV_Z` its axes), so the model pipeline
//! (family 6, `base_surface`) and the effects (`vs_fx_*`) need nothing else
//! of it but the `EV_BASE` rows.
//!
//! Seen from outside, the dock and the doors are drawn over the base's
//! body, with the corridor's beacons and the ship given priority.

use glam::{Quat, Vec3};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use super::base_mesh::{self, BERTHS, GANTRY, LOWER, TOOL, UPPER, piece};
use super::encounters::{FX_BEAM, FX_BRIGHT, FX_DIM, FX_GLINT, Fx, fx_falloff};
use super::layout::*;
use super::models::{self, Instance, Key};
use super::tour::BaseScene;
use super::tour::BaseStage;
use super::tour::starbase::{
    DOOR, HAB_LENGTH, HAB_RADIUS, HAB_START, LOCK, SERVICE, THROAT, cradle_z, doors,
    hab_end,
};

/// Beyond this, metres from the camera, a band of city is drawn plainer.
const CITY_NEAR: f32 = 2300.0;
/// Seen from outside, the dock is drawn from this far out.
const DOCK_RANGE: f64 = 400_000.0;

/// The cradle, where the ship rests in the bay.
fn cradle() -> Vec3 {
    Vec3::new(0.0, 0.0, cradle_z() as f32)
}

/// The shaders' rows for the base (`EV_BASE` and the frame's own).
pub(super) fn rows(b: &BaseScene, ev: &mut [[f32; 4]; EV_ROWS]) {
    let v4 = |v: [f64; 3], w: f32| [v[0] as f32, v[1] as f32, v[2] as f32, w];
    ev[EV_EVENT] = [0.0, b.clock as f32, 1.0, 0.0];
    ev[EV_SHIP] = v4(b.ship, 0.0);
    ev[EV_X] = v4(b.basis[0], 0.0);
    ev[EV_Y] = v4(b.basis[1], 0.0);
    ev[EV_Z] = v4(b.basis[2], 0.0);
    ev[EV_STATE] = [0.0, 1.0, 0.0, 0.0];
    ev[EV_HIT] = [0.0, 0.0, b.shake as f32, 0.0];
    let serviced = match b.stage {
        BaseStage::Service => smoothstep(SERVICE * 0.8, SERVICE * 0.9, b.local),
        BaseStage::Undock => 1.0,
        _ => 0.0,
    };
    ev[EV_BASE] = [
        if b.inside { 2.0 } else { 1.0 },
        b.clock as f32,
        (b.seed % 997) as f32,
        serviced as f32,
    ];
    ev[EV_BASE + 1] = [0.0; 4];
    ev[EV_BASE + 2] = [0.0; 4];
    ev[EV_BASE + 3] = match arc(b) {
        Some((at, flash)) => [at.x, at.y, at.z, flash],
        None => [0.0; 4],
    };
}

fn instance(at: Vec3, size: f32, turn: Quat, look: [f32; 4]) -> Instance {
    Instance {
        place: [at.x, at.y, at.z, size],
        turn: turn.to_array(),
        look,
    }
}

/// How far the clamps have closed, 0..1.
#[cfg(test)]
pub(super) fn clamped(b: &BaseScene) -> f32 {
    (match b.stage {
        BaseStage::Berth => smoothstep(super::tour::starbase::BERTH - 2.2, super::tour::starbase::BERTH - 1.2, b.local),
        BaseStage::Service => 1.0,
        BaseStage::Undock => 1.0 - smoothstep(0.1, 1.0, b.local),
        _ => 0.0,
    }) as f32
}

/// A service arm: where it hangs from the gantry, and its tool
/// (`piece::WELDER`, `COUPLER`, `SCANNER`).
struct Arm {
    base: Vec3,
    tool: u32,
}

fn arms() -> [Arm; 3] {
    let (y, z) = GANTRY;
    [
        Arm {
            base: Vec3::new(-34.0, y - 6.0, z),
            tool: piece::WELDER,
        },
        Arm {
            base: Vec3::new(34.0, y - 6.0, z),
            tool: piece::COUPLER,
        },
        Arm {
            base: Vec3::new(0.0, y - 6.0, z - 4.0),
            tool: piece::SCANNER,
        },
    ]
}

/// The work along the hull just under the canopy's frame, out of sight
/// below it: where each arm's tool tip goes `local` seconds into the
/// service, and whether it is at work there. The welder runs a seam across
/// the nose twice; the coupler plugs in at the right; the scanner hangs
/// over the nose and sweeps its line down the hull.
fn tip(arm: usize, local: f64) -> (Vec3, bool) {
    let c = cradle();
    let a = arms();
    let rest = a[arm].base + Vec3::new(0.0, -22.0, -14.0);
    // Out from rest from `t0`, back by `t1`.
    let span = |t0: f64, t1: f64| {
        (smoothstep(t0, t0 + 2.0, local) * (1.0 - smoothstep(t1 - 2.0, t1, local))) as f32
    };
    let (work, out, busy) = match arm {
        0 => {
            let u = (((local - 2.0) / 5.0).rem_euclid(1.0)) as f32;
            let weld = c + Vec3::new(-7.0 + 14.0 * u, -11.0, 22.0 + 1.5 * (u * PI).sin());
            let on = (2.0..7.0).contains(&local) || (26.0..31.0).contains(&local);
            (weld, span(0.0, 8.5).max(span(24.0, 32.5)), on)
        }
        1 => (
            c + Vec3::new(12.0, -12.5, 20.0),
            span(8.0, 24.0),
            (10.2..21.8).contains(&local),
        ),
        _ => {
            let u = ((local - 24.0) / 8.0).clamp(0.0, 1.0) as f32;
            let at = c + Vec3::new(-6.0 + 12.0 * u, 13.0, 30.0);
            (at, span(23.0, 33.0), (25.0..32.0).contains(&local))
        }
    };
    (rest.lerp(work, out), busy && out > 0.95)
}

/// Where the arms' tips are now, for the stage: at rest but in the service.
fn tips(b: &BaseScene) -> [(Vec3, bool); 3] {
    let local = if b.stage == BaseStage::Service {
        b.local
    } else {
        -10.0
    };
    [0, 1, 2].map(|k| tip(k, local))
}

/// The arc light while a weld is struck: where and how bright, flickering.
pub(super) fn arc(b: &BaseScene) -> Option<(Vec3, f32)> {
    if !b.inside || b.stage != BaseStage::Service {
        return None;
    }
    let (at, on) = tips(b)[0];
    if !on {
        return None;
    }
    let t = b.clock as f32;
    let flicker = 0.6 + 0.4 * ((t * 37.0).sin() * (t * 23.0 + 1.3).sin()).abs();
    Some((at, flicker))
}

/// The two-bone reach from `base` toward `wrist`: the elbow, kept above
/// the line between them and toward the camera.
fn elbow(base: Vec3, wrist: Vec3) -> Vec3 {
    let span = (wrist - base).length().clamp(1.0, UPPER + LOWER - 0.5);
    let way = (wrist - base).normalize_or(Vec3::NEG_Y);
    let along = (UPPER * UPPER - LOWER * LOWER + span * span) / (2.0 * span);
    let out = (UPPER * UPPER - along * along).max(0.0).sqrt();
    let want = Vec3::new(0.0, 0.6, -0.8);
    let mut pole = want - way * want.dot(way);
    if pole.length() < 1e-3 {
        pole = Vec3::Z - way * Vec3::Z.dot(way);
    }
    base + way * along + pole.normalize() * out
}

/// Where the ship is, in the base's frame.
fn ship(b: &BaseScene) -> Vec3 {
    Vec3::new(b.ship[0] as f32, b.ship[1] as f32, b.ship[2] as f32)
}

/// Every mesh of the base placed for this moment, into `out`.
/// What orbits the base: a piece (`piece::STATION` and on), where it is
/// now in the base's frame, which way it is turned, how large.
pub(super) struct Orbiter {
    pub(super) piece: u32,
    pub(super) at: Vec3,
    pub(super) turn: Quat,
    pub(super) size: f32,
}

/// The base's orbiters at `b`'s moment, those hidden behind its globe left
/// out: two ring stations, two spire stations, four railgun platforms and
/// a swarm of sensor satellites, each in its own orbit; most over the
/// near side round the corridor in, a few close by it.
pub(super) fn orbiters(b: &BaseScene) -> Vec<Orbiter> {
    let seed = b.seed as u32;
    let r = b.radius as f32;
    let centre = Vec3::new(0.0, 0.0, r);
    let eye = ship(b);
    let t = b.clock as f32;
    let mut out = Vec::new();
    let kinds = [
        (piece::STATION, 2, (250e3f32, 600e3f32), (0.12f32, 0.8f32)),
        (piece::SPIRE, 2, (150e3, 400e3), (0.1, 0.8)),
        (piece::PLATFORM, 4, (60e3, 300e3), (0.03, 0.7)),
        (piece::ARRAY, 18, (15e3, 200e3), (0.012, 0.7)),
    ];
    for (kind, count, (low, high), (near, far)) in kinds {
        for n in 0..count {
            let h = |k: u32| base_mesh::hash(seed, kind * 100 + n, k);
            let height = low + (high - low) * h(1);
            let tilt = near + (far - near) * h(2) * h(2);
            let round = TAU * h(3);
            let from = Vec3::new(tilt.sin() * round.cos(), tilt.sin() * round.sin(), -tilt.cos());
            // Its orbit: about an axis square to where it starts, slowly.
            let axis = from.cross(Vec3::new(h(4) - 0.5, h(5) - 0.5, h(6) - 0.5)).normalize_or(Vec3::X);
            let rate = (0.0008 + 0.0025 * h(7)) * (r / (r + height)).powf(1.5);
            let dir = Quat::from_axis_angle(axis, rate * t) * from;
            let at = centre + dir * (r + height);
            // Hidden if the globe is between.
            let to = at - eye;
            let s = ((centre - eye).dot(to) / to.length_squared()).clamp(0.0, 1.0);
            if (eye + to * s - centre).length() < r * 0.999 {
                continue;
            }
            let (turn, size) = match kind {
                piece::STATION => (
                    Quat::from_rotation_arc(Vec3::Y, dir) * Quat::from_rotation_y(t * 0.01 * (1.0 + h(8))),
                    1.0 + 0.6 * h(9),
                ),
                piece::SPIRE => (Quat::from_rotation_arc(Vec3::Y, dir), 0.9 + 0.4 * h(9)),
                piece::PLATFORM => {
                    let aim = (dir + axis.cross(dir) * (h(8) - 0.5)).normalize();
                    (Quat::from_rotation_arc(Vec3::Z, aim), 1.0)
                }
                _ => (Quat::from_rotation_arc(Vec3::NEG_Y, -dir) * Quat::from_rotation_y(TAU * h(8)), 1.0),
            };
            out.push(Orbiter { piece: kind, at, turn, size });
        }
    }
    out
}

pub(super) fn instances(b: &BaseScene, out: &mut Vec<(Key, Instance)>) {
    let at = ship(b);
    let z = at.z as f64;
    if !b.inside {
        for (n, o) in orbiters(b).iter().enumerate() {
            // Marked as an orbiter for the shader, with its livery.
            let tone = base_mesh::hash(b.seed as u32, o.piece * 31 + n as u32, 77);
            out.push((Key::Base { piece: o.piece }, instance(o.at, o.size, o.turn, [1.0, tone, 0.0, 0.0])));
        }
    }
    if !b.inside && at.length() as f64 > DOCK_RANGE {
        return;
    }
    let none = [0.0; 4];
    let base = |piece| Key::Base { piece };
    let (outer, inner) = doors(z, b.stage.inner());
    let shut = if b.stage.inner() && b.stage != BaseStage::Tunnel {
        // Behind the ship on its way in, the inner doors stay open; on the
        // way out they are open for it.
        1.0
    } else {
        inner
    };
    // Outside, and from the airlock looking out: the dock and its doors.
    if !b.inside || z < LOCK + 200.0 {
        out.push((base(piece::DOCK), instance(Vec3::ZERO, 1.0, Quat::IDENTITY, none)));
        let slide = (THROAT * 1.3 * outer) as f32;
        for k in 0..2 {
            let turn = Quat::from_rotation_z(PI * k as f32);
            let along = turn * Vec3::X * slide;
            out.push((base(piece::OUTER_LEAF), instance(along, 1.0, turn, none)));
        }
    }
    // The airlock and its inner doors, from out on the corridor to just
    // inside the habitat.
    if z > -40_000.0 && z < HAB_START + 2500.0 {
        out.push((base(piece::AIRLOCK), instance(Vec3::ZERO, 1.0, Quat::IDENTITY, none)));
        let slide = (THROAT * shut) as f32;
        for k in 0..2 {
            let turn = Quat::from_rotation_z(PI * k as f32);
            let along = turn * Vec3::Y * slide;
            out.push((base(piece::INNER_LEAF), instance(along, 1.0, turn, none)));
        }
    }
    // The habitat, once its doors are open.
    let open = b.inside && (z > LOCK || shut > 0.01);
    if !open {
        return;
    }
    out.push((base(piece::NEAR_WALL), instance(Vec3::ZERO, 1.0, Quat::IDENTITY, none)));
    out.push((base(piece::FAR_WALL), instance(Vec3::ZERO, 1.0, Quat::IDENTITY, none)));
    // The city, a band of it a piece: three bands round, a light trough
    // between each, the first below the way in.
    let rings = (HAB_LENGTH as f32 / base_mesh::CITY_LENGTH) as u32;
    let r = HAB_RADIUS as f32;
    for band in 0..3u32 {
        let angle = -FRAC_PI_2 + TAU / 3.0 * band as f32;
        let turn = Quat::from_rotation_z(angle);
        for ring in 0..rings {
            let z0 = HAB_START as f32 + base_mesh::CITY_LENGTH * ring as f32;
            let middle = Vec3::new(
                (r - 60.0) * angle.cos(),
                (r - 60.0) * angle.sin(),
                z0 + base_mesh::CITY_LENGTH * 0.5,
            );
            let lod = u32::from((middle - at).length() > CITY_NEAR);
            let variant = (hash((b.seed as u32) ^ (ring * 3 + band) * 0x9e37) * 3.999) as u32;
            out.push((
                base(piece::CITY + variant * 2 + lod),
                instance(Vec3::new(0.0, 0.0, z0), 1.0, turn, none),
            ));
        }
    }
    if z < hab_end() - 3500.0 && b.stage == BaseStage::Tunnel {
        return;
    }
    out.push((base(piece::BAY), instance(Vec3::ZERO, 1.0, Quat::IDENTITY, none)));
    // Ships in the other berths, nose to the walls.
    for (k, &(x, bz)) in BERTHS.iter().enumerate() {
        let side = x.signum();
        let mut rng = super::system::Rng::new(b.seed ^ 0xbe47 ^ k as u64);
        let key = Key::Ship {
            design: (rng.next() % models::DESIGNS as u64) as u32,
            role: 1,
            variant: (rng.next() % models::VARIANTS as u64) as u32,
        };
        let turn = Quat::from_rotation_y(-side * FRAC_PI_2);
        out.push((
            key,
            instance(Vec3::new(x, -168.0, bz), 45.0, turn, [k as f32, 0.0, 0.0, 0.0]),
        ));
    }
    // The service arms, reaching their tools to their work: a joint at
    // each end of each link.
    for (arm, (tip, _)) in arms().iter().zip(tips(b)) {
        let way = (tip - arm.base).normalize_or(Vec3::NEG_Y);
        let wrist = tip - way * TOOL;
        let knee = elbow(arm.base, wrist);
        let reach = |from: Vec3, to: Vec3| Quat::from_rotation_arc(Vec3::Z, (to - from).normalize_or(Vec3::Z));
        out.push((base(piece::UPPER), instance(arm.base, 1.0, reach(arm.base, knee), none)));
        out.push((base(piece::LOWER), instance(knee, 1.0, reach(knee, wrist), none)));
        for joint in [arm.base, knee, wrist] {
            out.push((base(piece::JOINT), instance(joint, 1.0, Quat::IDENTITY, none)));
        }
        out.push((base(arm.tool), instance(wrist, 1.0, reach(wrist, tip), none)));
    }
}

/// A glint at `p`, `size` pixels.
fn glint(out: &mut [Vec<Fx>; 6], p: Vec3, size: f32, colour: [f32; 3]) {
    let peak = colour[0].max(colour[1]).max(colour[2]);
    if peak < FX_DIM {
        return;
    }
    let reach = |floor| {
        (6.0 * size * fx_falloff(0.15 * peak, floor))
            .max(size * (2.0 * fx_falloff(2.0 * peak, floor)).sqrt())
            + 1.0
    };
    out[FX_GLINT].push(Fx {
        a: [p.x, p.y, p.z, size],
        colour: [colour[0], colour[1], colour[2], 0.0],
        reach: [reach(FX_DIM), 0.0, 0.0, reach(FX_BRIGHT) / reach(FX_DIM)],
        ..Default::default()
    });
}

/// A beam from `a` to `b`, `w` pixels wide, steady.
fn beam(out: &mut [Vec<Fx>; 6], a: Vec3, b: Vec3, w: f32, colour: [f32; 3]) {
    let peak = colour[0].max(colour[1]).max(colour[2]);
    if peak < FX_DIM {
        return;
    }
    let span = (b - a).length();
    let m = (b - a) / span.max(1e-3);
    let reach = |floor| {
        (5.0 * w * fx_falloff(0.12 * peak, floor))
            .max(w * (2.0 * fx_falloff(1.6 * peak, floor)).sqrt())
            + 1.0
    };
    out[FX_BEAM].push(Fx {
        a: [a.x, a.y, a.z, w],
        b: [m.x, m.y, m.z, span],
        colour: [colour[0], colour[1], colour[2], -1.0],
        reach: [reach(FX_DIM), 0.0, 0.0, reach(FX_BRIGHT) / reach(FX_DIM)],
    });
}

fn hash(n: u32) -> f32 {
    let mut h = n.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    (h & 0xffff) as f32 / 65535.0
}

/// The habitat's air traffic: lanes of craft along it over the city, some
/// each way, their lights white coming and red going. Those within
/// `reach` metres of `near` only.
fn traffic(out: &mut [Vec<Fx>; 6], t: f32, near: Vec3, reach: f32) {
    let r = HAB_RADIUS as f32;
    let (z0, length) = (HAB_START as f32 + 150.0, HAB_LENGTH as f32 - 300.0);
    for k in 0..64u32 {
        let band = (k % 3) as f32;
        let angle = -FRAC_PI_2 + TAU / 3.0 * band + (hash(k + 7) - 0.5) * 1.4;
        let height = 90.0 + 260.0 * hash(k + 19);
        let speed = (35.0 + 70.0 * hash(k + 31)) * if hash(k + 43) < 0.5 { 1.0 } else { -1.0 };
        let z = z0 + (hash(k + 53) * length + speed * t).rem_euclid(length);
        let p = Vec3::new((r - height) * angle.cos(), (r - height) * angle.sin(), z);
        if (p - near).length() > reach {
            continue;
        }
        // Coming toward the camera shows its headlights, going its tail.
        let toward = (near.z - z) * speed > 0.0;
        let colour = if toward {
            [1.6, 1.5, 1.3]
        } else {
            [1.5, 0.12, 0.06]
        };
        glint(out, p, 1.1, colour);
    }
}

/// The base's lights this frame, by kind (`FX_KINDS`). Outside: the
/// corridor's beacons running in to the mouth, the ship given priority, the
/// red lights on the rampart's masts. Inside: the airlock's guide lights
/// running in, the habitat's air traffic, the bay's beacons, and in the
/// service the weld's arc and sparks, the coupling's glow, the scanner's
/// line.
pub(super) fn effects(b: &BaseScene) -> [Vec<Fx>; 6] {
    let mut out: [Vec<Fx>; 6] = Default::default();
    let t = b.clock as f32;
    let at = ship(b);
    let blink = |rate: f32, phase: f32| (t * rate + phase).fract() < 0.18;
    if !b.inside || at.z < LOCK as f32 {
        // The masts' red lights on the rampart.
        for k in (0..base_mesh::SPOKES).step_by(2) {
            let (foot, h) = base_mesh::tower(k);
            if blink(0.9, k as f32 * 0.13) {
                glint(&mut out, foot - Vec3::Z * (h + 262.0), 1.6, [1.8, 0.12, 0.05]);
            }
        }
    }
    if !b.inside {
        // The orbiters' running lights: round the stations' rings, the
        // spires' masts, the platforms' muzzles charging.
        for (n, o) in orbiters(b).iter().enumerate() {
            let phase = n as f32 * 0.37;
            match o.piece {
                piece::STATION => {
                    for k in 0..4 {
                        let a = TAU * k as f32 / 4.0;
                        let p = Vec3::new(a.cos(), 0.0, a.sin()) * base_mesh::STATION_RING;
                        if blink(0.7, phase + k as f32 * 0.25) {
                            glint(&mut out, o.at + o.turn * (p * o.size), 1.4, [1.6, 1.5, 1.2]);
                        }
                    }
                }
                piece::SPIRE => {
                    if blink(0.9, phase) {
                        glint(&mut out, o.at + o.turn * (Vec3::Y * base_mesh::SPIRE_TOP * o.size), 1.5, [1.8, 0.15, 0.05]);
                    }
                }
                piece::PLATFORM => {
                    let charge = 0.5 + 0.5 * (t * 0.6 + phase).sin();
                    glint(
                        &mut out,
                        o.at + o.turn * (Vec3::Z * (base_mesh::MUZZLE + 60.0)),
                        2.2,
                        [0.3 * charge, 0.8 * charge, 1.6 * charge],
                    );
                }
                _ => {}
            }
        }
        // The corridor's beacons, two lines of them, a pulse running in.
        if at.z > -90_000.0 && at.z < 0.0 {
            for k in 1..=20 {
                let z = -2000.0 * k as f32;
                let pulse = (1.0 - ((t * 0.8 - k as f32 * 0.08).rem_euclid(1.0))).powi(6);
                for x in [-700.0f32, 700.0] {
                    glint(
                        &mut out,
                        Vec3::new(x, 0.0, z),
                        1.4,
                        [0.25 + 1.6 * pulse, 0.9 + 1.2 * pulse, 0.6 + 0.8 * pulse],
                    );
                }
            }
        }
        if let Some([x, y, z, shown]) = b.traffic {
            let p = Vec3::new(x as f32, y as f32, z as f32);
            let s = shown as f32;
            glint(&mut out, p, 2.6, [0.8 * s, 0.9 * s, 1.6 * s]);
            let on = if blink(1.5, 0.0) { 1.0 } else { 0.0 };
            glint(
                &mut out,
                p + Vec3::new(30.0, 0.0, 0.0),
                1.2,
                [1.4 * s * on, 0.1 * s * on, 0.05 * s * on],
            );
        }
        return out;
    }
    // The airlock's guide lights along its floor, a run of them flowing
    // the way the ship goes.
    if at.z < HAB_START as f32 + 300.0 {
        let sense = if b.stage == BaseStage::Tunnel { 1.0 } else { -1.0 };
        let floor = -(THROAT as f32) + 3.0;
        for k in 1..=16 {
            let z = at.z + sense * 40.0 * k as f32;
            if z < DOOR as f32 || z > HAB_START as f32 {
                continue;
            }
            let pulse = (1.0 - ((t * 1.6 - k as f32 * 0.12).rem_euclid(1.0))).powi(4);
            for x in [-14.0f32, 14.0] {
                glint(
                    &mut out,
                    Vec3::new(x, floor, z),
                    1.3,
                    [0.3 + 1.4 * pulse, 0.8 + 1.0 * pulse, 1.2 + 0.6 * pulse],
                );
            }
        }
    }
    if at.z > LOCK as f32 && at.z < hab_end() as f32 + 100.0 {
        traffic(&mut out, t, at, 3200.0);
    }
    if at.z < hab_end() as f32 - 1500.0 {
        return out;
    }
    // The berths' beacons, and the cradle's: amber while the clamps work,
    // green once the service is done.
    let c = cradle();
    let done = matches!(b.stage, BaseStage::Undock)
        || (b.stage == BaseStage::Service && b.local > SERVICE * 0.85);
    for (k, &(x, z)) in BERTHS.iter().enumerate() {
        if blink(0.7, k as f32 * 0.31) {
            for sz in [-1.0f32, 1.0] {
                glint(&mut out, Vec3::new(x, -186.0, z + sz * 78.0), 1.4, [1.6, 0.7, 0.1]);
            }
        }
    }
    let colour = if done { [0.2, 1.5, 0.4] } else { [1.6, 0.8, 0.1] };
    if (t * 1.2).fract() < 0.5 {
        let (y, z) = GANTRY;
        for x in [-150.0f32, -60.0, 60.0, 150.0] {
            glint(&mut out, Vec3::new(x, y - 6.0, z), 1.6, colour);
        }
    }
    if b.stage != BaseStage::Service {
        return out;
    }
    let tips = tips(b);
    // The weld: its arc, and sparks thrown off it, up into view, falling
    // and fading.
    if let Some((p, flash)) = arc(b) {
        glint(&mut out, p, 5.0 * flash, [1.6 * flash, 1.8 * flash, 2.4 * flash]);
        for i in 0..44u32 {
            let life = 1.1;
            let age = (t / life + hash(i)).fract();
            let up = 0.45 + 0.55 * hash(i + 101);
            let around = TAU * hash(i + 211);
            let speed = 6.0 + 10.0 * hash(i + 307);
            let v = Vec3::new(
                around.cos() * (1.0 - up * 0.6),
                up * 1.6,
                around.sin() * (1.0 - up * 0.6) - 0.4,
            ) * speed;
            let s = age * life;
            let q = p + v * s + Vec3::new(0.0, -9.8 * 0.5 * s * s * 2.0, 0.0);
            let heat = (1.0 - age) * (1.0 - age);
            glint(&mut out, q, 0.9, [2.0 * heat, 1.1 * heat, 0.35 * heat]);
        }
    }
    // The coupling's glow while fuel and coolant run.
    let (coupling, flowing) = tips[1];
    if flowing {
        let pulse = 0.6 + 0.4 * (t * 3.0).sin();
        glint(&mut out, coupling, 3.0, [0.2 * pulse, 1.0 * pulse, 1.4 * pulse]);
    }
    // The scanner's line down onto the hull, sweeping.
    let (scanning, on) = tips[2];
    if on {
        let hull = Vec3::new(scanning.x, c.y - 6.0, scanning.z - 10.0 + 4.0 * (t * 2.0).sin());
        beam(&mut out, scanning, hull, 1.4, [0.3, 1.6, 0.5]);
        glint(&mut out, scanning, 2.0, [0.3, 1.4, 0.4]);
    }
    out
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(stage: BaseStage, local: f64, z: f64) -> BaseScene {
        BaseScene {
            radius: 1.1e6,
            ship: [0.0, 0.0, z],
            heading: [0.0, 0.0, 1.0],
            basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            stage,
            local,
            clock: 100.0,
            inside: z > -30.0 && stage.inner(),
            seed: 5,
            traffic: None,
            shake: 0.0,
        }
    }

    #[test]
    fn the_arms_reach_their_work_and_keep_their_lengths() {
        for local in [0.0, 4.0, 12.0, 20.0, 28.0, 36.0] {
            for (k, arm) in arms().iter().enumerate() {
                let (tip, _) = tip(k, local);
                let way = (tip - arm.base).normalize();
                let wrist = tip - way * TOOL;
                let knee = elbow(arm.base, wrist);
                assert!(((knee - arm.base).length() - UPPER).abs() < 0.05, "arm {k} at {local}");
                assert!(
                    ((wrist - knee).length() - LOWER).abs() < 0.05,
                    "arm {k} at {local}: out of reach"
                );
            }
        }
    }

    #[test]
    fn the_weld_is_struck_below_the_view_and_only_in_service() {
        let z = cradle_z();
        assert!(arc(&scene(BaseStage::Service, 3.0, z)).is_some());
        assert!(arc(&scene(BaseStage::Service, 15.0, z)).is_none());
        assert!(arc(&scene(BaseStage::Berth, 3.0, z)).is_none());
        // Under the bottom of the frame (25 degrees down) from the cockpit.
        let (at, _) = arc(&scene(BaseStage::Service, 4.0, z)).unwrap();
        let rel = at - cradle();
        assert!(-rel.y / rel.z > 25f32.to_radians().tan(), "{rel}");
        assert_eq!(clamped(&scene(BaseStage::Service, 3.0, z)), 1.0);
        let fx = effects(&scene(BaseStage::Service, 3.0, z));
        let total: usize = fx.iter().map(|v| v.len()).sum();
        assert!(total > 20 && total <= super::super::encounters::FX_INSTANCES);
    }

    #[test]
    fn each_place_draws_what_can_be_seen_from_it() {
        let pieces = |b: &BaseScene| {
            let mut placed = Vec::new();
            instances(b, &mut placed);
            placed
                .into_iter()
                .filter_map(|(k, _)| match k {
                    Key::Base { piece } => Some(piece),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        // Out on the corridor: the dock and the doors, no city.
        let out = pieces(&scene(BaseStage::Approach, 5.0, -20_000.0));
        assert!(out.contains(&piece::DOCK) && out.contains(&piece::OUTER_LEAF));
        assert!(!out.iter().any(|&p| (piece::CITY..piece::STATION).contains(&p)));
        // Over the city: all of it, near bands in detail and far ones not,
        // and no dock.
        let mid = pieces(&scene(BaseStage::Tunnel, 20.0, HAB_START + 3000.0));
        let city = mid.iter().filter(|&&p| (piece::CITY..piece::STATION).contains(&p)).count();
        assert_eq!(city, 3 * base_mesh::CITY_RINGS as usize);
        assert!(mid.iter().any(|&p| (piece::CITY..piece::STATION).contains(&p) && (p - piece::CITY) % 2 == 0));
        assert!(mid.iter().any(|&p| (piece::CITY..piece::STATION).contains(&p) && (p - piece::CITY) % 2 == 1));
        assert!(!mid.contains(&piece::DOCK));
        // Docked: the bay and three arms.
        let docked = pieces(&scene(BaseStage::Service, 10.0, cradle_z()));
        assert!(docked.contains(&piece::BAY));
        assert_eq!(docked.iter().filter(|&&p| p == piece::UPPER).count(), 3);
        let mut placed = Vec::new();
        instances(&scene(BaseStage::Service, 10.0, cradle_z()), &mut placed);
        assert!(placed.len() <= super::super::MODEL_INSTANCES);
        // In the habitat the air traffic is about, within the budget.
        let fx = effects(&scene(BaseStage::Tunnel, 20.0, HAB_START + 3000.0));
        let total: usize = fx.iter().map(|v| v.len()).sum();
        assert!(total > 5 && total <= super::super::encounters::FX_INSTANCES);
    }
}
