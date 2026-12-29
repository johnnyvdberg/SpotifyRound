//! The base's lights that are not its meshes' own, drawn as the battles'
//! effects are. Outside: the corridor's beacons running in to the mouth and
//! the ship given priority, its engines. Inside: the airlock's guide lights,
//! the habitat's air traffic, the bay's beacons, and in the service the
//! weld's arc and sparks, the coupling's glow and the scanner's line.

use glam::Vec3;

use std::f32::consts::{FRAC_PI_2, TAU};

use super::super::encounters::{FX_BEAM, FX_BRIGHT, FX_DIM, FX_GLINT, Fx, fx_falloff};
use super::super::tour::starbase::{
    DOOR, HAB_LENGTH, HAB_RADIUS, HAB_START, LOCK, SERVICE, THROAT, hab_end,
};
use super::super::tour::{BaseScene, BaseStage};
use super::arms::{arc, tips};
use super::hash;
use super::mesh::bay::{BERTHS, GANTRY};
use super::scene::{cradle, ship};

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

/// The base's lights this frame, by kind (`FX_KINDS`).
pub fn effects(b: &BaseScene) -> [Vec<Fx>; 6] {
    let mut out: [Vec<Fx>; 6] = Default::default();
    let t = b.clock as f32;
    let eye = ship(b);
    if eye.z < 0.0 {
        // The corridor's beacons, two lines of them, a pulse running in.
        if eye.z > -90_000.0 {
            for k in 1..=20 {
                let z = -2000.0 * k as f32;
                if z < eye.z + 300.0 {
                    continue;
                }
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
            let at = Vec3::new(x as f32, y as f32, z as f32);
            let s = shown as f32;
            glint(&mut out, at, 2.6, [0.8 * s, 0.9 * s, 1.6 * s]);
            let blink = if (t * 1.5).fract() < 0.15 { 1.0 } else { 0.0 };
            glint(
                &mut out,
                at + Vec3::new(30.0, 0.0, 0.0),
                1.2,
                [1.4 * s * blink, 0.1 * s * blink, 0.05 * s * blink],
            );
        }
        return out;
    }
    if !b.inside {
        return out;
    }
    let at = eye;
    let blink = |rate: f32, phase: f32| (t * rate + phase).fract() < 0.18;
    // The airlock's guide lights along its floor, a run of them flowing
    // the way the ship goes.
    if at.z < HAB_START as f32 + 300.0 {
        let sense = if b.stage == BaseStage::Tunnel {
            1.0
        } else {
            -1.0
        };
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
                glint(
                    &mut out,
                    Vec3::new(x, -186.0, z + sz * 78.0),
                    1.4,
                    [1.6, 0.7, 0.1],
                );
            }
        }
    }
    let colour = if done {
        [0.2, 1.5, 0.4]
    } else {
        [1.6, 0.8, 0.1]
    };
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
        glint(
            &mut out,
            p,
            5.0 * flash,
            [1.6 * flash, 1.8 * flash, 2.4 * flash],
        );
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
        glint(
            &mut out,
            coupling,
            3.0,
            [0.2 * pulse, 1.0 * pulse, 1.4 * pulse],
        );
    }
    // The scanner's line down onto the hull, sweeping.
    let (scanning, on) = tips[2];
    if on {
        let hull = Vec3::new(
            scanning.x,
            c.y - 6.0,
            scanning.z - 10.0 + 4.0 * (t * 2.0).sin(),
        );
        beam(&mut out, scanning, hull, 1.4, [0.3, 1.6, 0.5]);
        glint(&mut out, scanning, 2.0, [0.3, 1.4, 0.4]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::test_scene;
    use super::*;
    use crate::solar::encounters::FX_INSTANCES;
    use crate::solar::tour::starbase::cradle_z;

    #[test]
    fn every_place_has_its_lights_within_the_budget() {
        let mut outside = test_scene(BaseStage::Approach, 30.0, [0.0, 0.0, -50_000.0]);
        outside.inside = false;
        let count = |b: &BaseScene| {
            let total: usize = effects(b).iter().map(|v| v.len()).sum();
            assert!(total <= FX_INSTANCES, "{total}");
            total
        };
        assert!(count(&outside) > 0);
        let at = |stage, local, z| test_scene(stage, local, [0.0, 0.0, z]);
        // The airlock's guides, the air traffic, the weld and its sparks.
        assert!(count(&at(BaseStage::Tunnel, 6.0, DOOR + 100.0)) > 4);
        assert!(count(&at(BaseStage::Tunnel, 20.0, HAB_START + 3000.0)) > 5);
        assert!(count(&at(BaseStage::Service, 3.0, cradle_z())) > 20);
    }
}
