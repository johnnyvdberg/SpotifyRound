//! The bay's service arms: where each hangs, how it reaches its tool to its
//! work along the ship's nose, and the light of the welder's arc.

use glam::Vec3;
use std::f32::consts::PI;

use super::super::tour::{BaseScene, BaseStage};
use super::mesh::bay::{GANTRY, LOWER, UPPER};
use super::mesh::piece;
use super::scene::cradle;
use super::smoothstep;

/// A service arm: where it hangs from the gantry, and its tool
/// (`piece::WELDER`, `COUPLER`, `SCANNER`).
pub(super) struct Arm {
    pub base: Vec3,
    pub tool: u32,
}

pub(super) fn arms() -> [Arm; 3] {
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
pub(super) fn tips(b: &BaseScene) -> [(Vec3, bool); 3] {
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
pub(super) fn elbow(base: Vec3, wrist: Vec3) -> Vec3 {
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

#[cfg(test)]
mod tests {
    use super::super::mesh::bay::TOOL;
    use super::super::test_scene;
    use super::*;
    use crate::solar::tour::starbase::cradle_z;

    #[test]
    fn the_arms_reach_their_work_and_keep_their_lengths() {
        for local in [0.0, 4.0, 12.0, 20.0, 28.0, 36.0] {
            for (k, arm) in arms().iter().enumerate() {
                let (tip, _) = tip(k, local);
                let way = (tip - arm.base).normalize();
                let wrist = tip - way * TOOL;
                let knee = elbow(arm.base, wrist);
                assert!(
                    ((knee - arm.base).length() - UPPER).abs() < 0.05,
                    "arm {k} at {local}"
                );
                assert!(
                    ((wrist - knee).length() - LOWER).abs() < 0.05,
                    "arm {k} at {local}: out of reach"
                );
            }
        }
    }

    #[test]
    fn the_weld_is_struck_below_the_view_and_only_in_service() {
        let at = [0.0, 0.0, cradle_z()];
        assert!(arc(&test_scene(BaseStage::Service, 3.0, at)).is_some());
        assert!(arc(&test_scene(BaseStage::Service, 15.0, at)).is_none());
        assert!(arc(&test_scene(BaseStage::Berth, 3.0, at)).is_none());
        // Under the bottom of the frame (25 degrees down) from the cockpit.
        let (weld, _) = arc(&test_scene(BaseStage::Service, 4.0, at)).unwrap();
        let rel = weld - cradle();
        assert!(-rel.y / rel.z > 25f32.to_radians().tan(), "{rel}");
    }
}
