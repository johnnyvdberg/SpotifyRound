//! What orbits the starbase's world, seen on the way in and the climb out:
//! two ring stations, two spire stations, four railgun platforms and a
//! swarm of sensor satellites, each on a slow orbit of its own drawn from
//! the base's seed, and hidden when the world is between it and the ship.

use std::f32::consts::TAU;

use glam::{Quat, Vec3};

use super::super::tour::BaseScene;
use super::mesh::piece;
use super::scene::ship;

/// One placed for the moment: its piece, where, turned how and how big,
/// and its livery's tone, 0..1.
pub(crate) struct Orbiter {
    pub piece: u32,
    pub at: Vec3,
    pub turn: Quat,
    pub size: f32,
    pub tone: f32,
}

/// A number 0..1 of the seed's, the kind's, the one's and the question's.
fn roll(seed: u64, kind: u32, n: u32, k: u32) -> f32 {
    super::hash(
        (seed as u32)
            ^ kind.wrapping_mul(0x9e37)
            ^ n.wrapping_mul(0x85eb_ca6b)
            ^ k.wrapping_mul(0xc2b2_ae35),
    )
}

pub(crate) fn orbiters(b: &BaseScene) -> Vec<Orbiter> {
    let r = b.world as f32;
    let centre = Vec3::new(0.0, 0.0, b.centre as f32);
    let eye = ship(b);
    let t = b.clock as f32;
    let mut out = Vec::new();
    // Each kind: how many, the heights over the world they keep to (above
    // the megastructure's own thirty kilometres), and how far round from
    // over the mouth they start, radians.
    let kinds = [
        (
            piece::ORBIT_STATION,
            2,
            (300e3f32, 900e3f32),
            (0.12f32, 0.8f32),
        ),
        (piece::ORBIT_SPIRE, 2, (200e3, 600e3), (0.1, 0.8)),
        (piece::ORBIT_PLATFORM, 4, (90e3, 400e3), (0.04, 0.7)),
        (piece::ORBIT_ARRAY, 18, (50e3, 300e3), (0.02, 0.7)),
    ];
    for (kind, count, (low, high), (near, far)) in kinds {
        for n in 0..count {
            let h = |k: u32| roll(b.seed, kind, n, k);
            let height = low + (high - low) * h(1);
            let tilt = near + (far - near) * h(2) * h(2);
            let round = TAU * h(3);
            // Out from the centre over the mouth is -z.
            let from = Vec3::new(
                tilt.sin() * round.cos(),
                tilt.sin() * round.sin(),
                -tilt.cos(),
            );
            let axis = from
                .cross(Vec3::new(h(4) - 0.5, h(5) - 0.5, h(6) - 0.5))
                .normalize_or(Vec3::X);
            let rate = (0.0008 + 0.0025 * h(7)) * (r / (r + height)).powf(1.5);
            let dir = Quat::from_axis_angle(axis, rate * t) * from;
            let at = centre + dir * (r + height);
            // Hidden if the world is between.
            let to = at - eye;
            let s = ((centre - eye).dot(to) / to.length_squared()).clamp(0.0, 1.0);
            if (eye + to * s - centre).length() < r * 0.999 {
                continue;
            }
            let (turn, size) = match kind {
                piece::ORBIT_STATION => (
                    Quat::from_rotation_arc(Vec3::Y, dir)
                        * Quat::from_rotation_y(t * 0.01 * (1.0 + h(8))),
                    1.0 + 0.6 * h(9),
                ),
                piece::ORBIT_SPIRE => (Quat::from_rotation_arc(Vec3::Y, dir), 0.9 + 0.4 * h(9)),
                piece::ORBIT_PLATFORM => {
                    let aim = (dir + axis.cross(dir) * (h(8) - 0.5)).normalize();
                    (Quat::from_rotation_arc(Vec3::Z, aim), 1.0)
                }
                _ => (
                    Quat::from_rotation_arc(Vec3::NEG_Y, -dir) * Quat::from_rotation_y(TAU * h(8)),
                    1.0,
                ),
            };
            out.push(Orbiter {
                piece: kind,
                at,
                turn,
                size,
                tone: h(10),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solar::tour::BaseStage;

    #[test]
    fn they_orbit_clear_of_the_world_and_hide_behind_it() {
        let mut b = super::super::test_scene(BaseStage::Approach, 0.0, [0.0, 0.0, -400_000.0]);
        b.inside = false;
        let seen = orbiters(&b);
        assert!(!seen.is_empty());
        let centre = Vec3::new(0.0, 0.0, b.centre as f32);
        for o in &seen {
            assert!(
                (o.at - centre).length() > b.world as f32 + 40e3,
                "{:?}",
                o.at
            );
        }
        // From over the far side of the world, those over the mouth hide.
        b.ship = [0.0, 0.0, b.centre * 2.0 + 400_000.0];
        assert!(orbiters(&b).len() < 26);
    }
}
