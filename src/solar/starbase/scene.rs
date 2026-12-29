//! A moment of a starbase visit as the frame draws it: the shaders' rows
//! for it, and every mesh placed.

use glam::{Quat, Vec3};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use super::super::layout::*;
use super::super::models::{self, Instance, Key};
use super::super::tour::starbase::{
    FUNNEL, HAB_RADIUS, HAB_START, LOCK, SERVICE, THROAT, cradle_z, hab_end,
};
use super::super::tour::{BaseScene, BaseStage};
use super::arms::{arc, arms, elbow, tips};
use super::mesh::bay::{BERTHS, TOOL};
use super::mesh::habitat::{CITY_LENGTH, CITY_RINGS, CITY_VARIANTS};
use super::mesh::piece;
use super::{hash, smoothstep};

/// The megastructure and its entrance are drawn from this far out, metres:
/// from the orbit, where it is a few pixels across.
const SEEN_FROM: f64 = 6_000_000.0;
/// Beyond this, metres from the camera, a band of city is drawn plainer.
const CITY_NEAR: f32 = 2300.0;
/// What is this many metres behind the camera is out of the round frame,
/// whatever its height over the city and the little its nose is down.
const BEHIND: f32 = 200.0;

/// The cradle, where the ship rests in the bay.
pub(super) fn cradle() -> Vec3 {
    Vec3::new(0.0, 0.0, cradle_z() as f32)
}

pub(super) fn ship(b: &BaseScene) -> Vec3 {
    Vec3::new(b.ship[0] as f32, b.ship[1] as f32, b.ship[2] as f32)
}

/// Whether something between depths `z0` and `z1` can show: not behind the
/// camera, once that looks along the way in or out.
fn ahead(b: &BaseScene, z0: f32, z1: f32) -> bool {
    let z = b.ship[2] as f32;
    if b.heading[2] > 0.9 {
        z1 > z - BEHIND
    } else if b.heading[2] < -0.9 {
        z0 < z + BEHIND
    } else {
        true
    }
}

/// The shaders' rows for the base (`EV_BASE` and the frame's own).
pub fn rows(b: &BaseScene, ev: &mut [[f32; 4]; EV_ROWS]) {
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
        // Drawn over its world, or alone.
        if b.inside { 2.0 } else { 1.0 },
        b.clock as f32,
        (b.seed % 997) as f32,
        serviced as f32,
    ];
    ev[EV_BASE + 1] = match arc(b) {
        Some((at, flash)) => [at.x, at.y, at.z, flash],
        None => [0.0; 4],
    };
    ev[EV_BASE + 2] = [0.0; 4];
    // The depth resolves a few hundred metres inside, kilometres above the
    // megastructure, more the further out.
    let far = (b.ship[0].powi(2) + b.ship[1].powi(2) + b.ship[2].powi(2)).sqrt();
    let reach = if b.ship[2] < -100.0 {
        (far * 0.3).max(15_000.0)
    } else {
        400.0
    };
    ev[EV_BASE + 3] = v4(b.sun, reach as f32);
}

pub(super) fn instance(at: Vec3, size: f32, turn: Quat, look: [f32; 4]) -> Instance {
    Instance {
        place: [at.x, at.y, at.z, size],
        turn: turn.to_array(),
        look,
    }
}

pub(super) fn base(piece: u32) -> Key {
    Key::Base { piece }
}

/// Every mesh of the base placed for this moment, into `out`: the
/// megastructure and the entrance from outside and on the way down; the
/// airlock and its doors; the habitat, its end walls and its city; the bay,
/// the ships in its berths and its service arms.
pub fn instances(b: &BaseScene, out: &mut Vec<(Key, Instance)>) {
    let at = ship(b);
    let z = b.ship[2];
    let none = [0.0; 4];
    let far = at.length() as f64;
    let whole = |piece| (base(piece), instance(Vec3::ZERO, 1.0, Quat::IDENTITY, none));
    // The megastructure and the entrance; from below, on the way out, the
    // entrance alone, through the open doors.
    if z < FUNNEL + 400.0 && far < SEEN_FROM {
        out.extend([piece::PLATING, piece::STRUCTURE, piece::ENTRANCE].map(whole));
    } else if b.stage == BaseStage::Outbound && b.doors[0] > 0.0 {
        out.push(whole(piece::ENTRANCE));
    }
    if !b.inside {
        // What orbits the world, with its livery's tone (`look.y`): drawn
        // by a pipeline of its own (`models::BASE_ORBIT`).
        for o in super::orbit::orbiters(b) {
            out.push((
                base(o.piece),
                instance(o.at, o.size, o.turn, [0.0, o.tone, 0.0, 0.0]),
            ));
        }
    }
    // The doors' leaves, each pair slid apart as they open: seen from the
    // corridor on, the outer ones from outside too.
    let mut leaves = |piece, way: Vec3, slide: f64| {
        for k in 0..2 {
            let turn = Quat::from_rotation_z(PI * k as f32);
            out.push((
                base(piece),
                instance(turn * way * slide as f32, 1.0, turn, none),
            ));
        }
    };
    let lock_shown = z > -40_000.0 && ahead(b, 0.0, HAB_START as f32);
    if lock_shown {
        leaves(piece::OUTER_LEAF, Vec3::X, THROAT * 1.3 * b.doors[0]);
        leaves(piece::INNER_LEAF, Vec3::Y, THROAT * b.doors[1]);
        out.push(whole(piece::AIRLOCK));
    }
    // The habitat, once its doors are open.
    if !b.inside || (b.doors[1] <= 0.01 && z < LOCK) {
        return;
    }
    let (start, end) = (HAB_START as f32, hab_end() as f32);
    if ahead(b, start, start + 200.0) {
        out.push(whole(piece::NEAR_WALL));
    }
    if ahead(b, end - 200.0, end) {
        out.push(whole(piece::FAR_WALL));
    }
    // The city, a band of it a piece: three bands round, a light trough
    // between each, the first below the way in.
    let r = HAB_RADIUS as f32 - 60.0;
    for ring in 0..CITY_RINGS {
        let z0 = start + CITY_LENGTH * ring as f32;
        if !ahead(b, z0, z0 + CITY_LENGTH) {
            continue;
        }
        for band in 0..3u32 {
            let angle = -FRAC_PI_2 + TAU / 3.0 * band as f32;
            let middle = Vec3::new(r * angle.cos(), r * angle.sin(), z0 + CITY_LENGTH * 0.5);
            let lod = u32::from((middle - at).length() > CITY_NEAR);
            let roll = hash((b.seed as u32) ^ ((ring * 3 + band) * 0x9e37));
            let variant = ((roll * CITY_VARIANTS as f32) as u32).min(CITY_VARIANTS - 1);
            out.push((
                base(piece::CITY + variant * 2 + lod),
                instance(
                    Vec3::new(0.0, 0.0, z0),
                    1.0,
                    Quat::from_rotation_z(angle),
                    none,
                ),
            ));
        }
    }
    // The bay: too far off to make out from the near half of the way in.
    if (b.stage == BaseStage::Tunnel && z < hab_end() - 3500.0) || !ahead(b, end, end + 500.0) {
        return;
    }
    out.push(whole(piece::BAY));
    // Ships in the other berths, nose to the walls.
    for (k, &(x, bz)) in BERTHS.iter().enumerate() {
        let side = x.signum();
        let mut rng = super::super::system::Rng::new(b.seed ^ 0xbe47 ^ k as u64);
        let key = Key::Ship {
            design: (rng.next() % models::DESIGNS as u64) as u32,
            role: 1,
            variant: (rng.next() % models::VARIANTS as u64) as u32,
        };
        let turn = Quat::from_rotation_y(-side * FRAC_PI_2);
        out.push((key, instance(Vec3::new(x, -168.0, bz), 45.0, turn, none)));
    }
    // The service arms, reaching their tools to their work: a joint at
    // each end of each link.
    for (arm, (tip, _)) in arms().iter().zip(tips(b)) {
        let way = (tip - arm.base).normalize_or(Vec3::NEG_Y);
        let wrist = tip - way * TOOL;
        let knee = elbow(arm.base, wrist);
        let reach = |from: Vec3, to: Vec3| {
            Quat::from_rotation_arc(Vec3::Z, (to - from).normalize_or(Vec3::Z))
        };
        out.push((
            base(piece::UPPER),
            instance(arm.base, 1.0, reach(arm.base, knee), none),
        ));
        out.push((
            base(piece::LOWER),
            instance(knee, 1.0, reach(knee, wrist), none),
        ));
        for joint in [arm.base, knee, wrist] {
            out.push((
                base(piece::JOINT),
                instance(joint, 1.0, Quat::IDENTITY, none),
            ));
        }
        out.push((
            base(arm.tool),
            instance(wrist, 1.0, reach(wrist, tip), none),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_scene;
    use super::*;
    use crate::solar::MODEL_INSTANCES;

    fn pieces(b: &BaseScene) -> Vec<u32> {
        let mut placed = Vec::new();
        instances(b, &mut placed);
        assert!(placed.len() <= MODEL_INSTANCES, "{} placed", placed.len());
        placed
            .into_iter()
            .filter_map(|(k, _)| match k {
                Key::Base { piece } => Some(piece),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn each_place_draws_what_can_be_seen_from_it() {
        let city = |p: &u32| (piece::CITY..piece::ORBIT_STATION).contains(p);
        // Out on the corridor: the megastructure and the doors, no city.
        let mut b = test_scene(BaseStage::Approach, 5.0, [0.0, 0.0, -20_000.0]);
        b.inside = false;
        let out = pieces(&b);
        assert!(out.contains(&piece::STRUCTURE) && out.contains(&piece::ENTRANCE));
        assert!(out.contains(&piece::OUTER_LEAF));
        assert!(!out.iter().any(city));
        // Over the city on the way in: what lies ahead of it, near bands in
        // detail and far ones not, and nothing of the outside.
        let mid = pieces(&test_scene(
            BaseStage::Tunnel,
            20.0,
            [0.0, -500.0, HAB_START + 1600.0],
        ));
        let bands = mid.iter().filter(|p| city(p)).count();
        assert!(bands >= 15 && bands < 3 * CITY_RINGS as usize, "{bands}");
        for lod in [0, 1] {
            assert!(mid.iter().any(|p| city(p) && (p - piece::CITY) % 2 == lod));
        }
        assert!(!mid.contains(&piece::ENTRANCE) && !mid.contains(&piece::NEAR_WALL));
        // Docked: the bay and three arms, the city behind.
        let docked = pieces(&test_scene(
            BaseStage::Service,
            10.0,
            [0.0, 0.0, cradle_z()],
        ));
        assert!(docked.contains(&piece::BAY) && !docked.iter().any(city));
        assert_eq!(docked.iter().filter(|&&p| p == piece::UPPER).count(), 3);
        // On the way out, the doors open and the entrance beyond them.
        let mut b = test_scene(BaseStage::Outbound, 20.0, [0.0, 0.0, HAB_START + 100.0]);
        b.heading = [0.0, 0.0, -1.0];
        let leaving = pieces(&b);
        assert!(leaving.contains(&piece::ENTRANCE) && leaving.contains(&piece::AIRLOCK));
        assert!(!leaving.contains(&piece::BAY));
    }
}
