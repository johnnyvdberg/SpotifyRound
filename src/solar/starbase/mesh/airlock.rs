//! The airlock below the entrance: an octagonal hall of ring frames, lit,
//! between two doors, each a pair of leaves that slide apart.

use glam::Vec3;
use std::f32::consts::{PI, TAU};

use super::super::super::models::part;
use super::super::super::tour::starbase::{DOOR, HAB_START, LOCK, THROAT};
use super::{Builder, band, octagon, parts, round};

/// An outer door's leaf: the right half of the doors, a slab across the
/// octagon from the middle out, behind the collar; the other is this
/// turned about the axis. Hazard stripes along the edge where they meet.
pub(super) fn outer_leaf(b: &mut Builder) {
    let r = THROAT as f32 * 1.12;
    let z = DOOR as f32;
    b.cuboid(
        Vec3::new(0.0, -r, z + 2.0),
        Vec3::new(r, r, z + 36.0),
        part::ACCENT,
    );
    b.facing(
        [
            Vec3::new(0.0, -r, z + 1.5),
            Vec3::new(14.0, -r, z + 1.5),
            Vec3::new(14.0, r, z + 1.5),
            Vec3::new(0.0, r, z + 1.5),
        ],
        -Vec3::Z,
        parts::HAZARD,
    );
    // Its plates: a raised panel in its middle.
    b.cuboid(
        Vec3::new(40.0, -r * 0.7, z - 2.0),
        Vec3::new(r * 0.85, r * 0.7, z + 3.0),
        part::HULL,
    );
}

/// An inner door's leaf: the upper half, across the airlock, the edge
/// where they meet in stripes.
pub(super) fn inner_leaf(b: &mut Builder) {
    let r = THROAT as f32;
    let z = LOCK as f32;
    b.cuboid(
        Vec3::new(-r, 0.0, z - 36.0),
        Vec3::new(r, r, z),
        part::ACCENT,
    );
    b.facing(
        [
            Vec3::new(-r, 0.0, z - 36.5),
            Vec3::new(r, 0.0, z - 36.5),
            Vec3::new(r, 12.0, z - 36.5),
            Vec3::new(-r, 12.0, z - 36.5),
        ],
        -Vec3::Z,
        parts::HAZARD,
    );
    for k in 0..3 {
        let y = 50.0 + 55.0 * k as f32;
        b.facing(
            [
                Vec3::new(-r * 0.8, y, z - 36.6),
                Vec3::new(r * 0.8, y, z - 36.6),
                Vec3::new(r * 0.8, y + 4.0, z - 36.6),
                Vec3::new(-r * 0.8, y + 4.0, z - 36.6),
            ],
            -Vec3::Z,
            parts::LIGHT,
        );
    }
}

/// The airlock: an octagonal hall from the outer doors to the habitat's
/// end wall, ring frames across it with lights round their inner faces,
/// a guide strip along its floor, the frame of the inner doors.
pub(super) fn airlock(b: &mut Builder) {
    let (z0, z1) = (DOOR as f32, HAB_START as f32);
    let inward = |a: f32| -Vec3::new(a.cos(), a.sin(), 0.0);
    let sides = 8;
    // The octagon with its corners on the divisions: a turn of half a side.
    let oct = |apothem: f32| move |a: f32| octagon(apothem, a);
    let frames = 8;
    let span = (LOCK as f32 - 40.0 - z0) / frames as f32;
    for k in 0..frames {
        let za = z0 + span * k as f32;
        let zb = za + span;
        let zf = zb - 8.0;
        // The wall between the frames.
        band_oct(b, sides, THROAT as f32, za, zf, part::HULL);
        // The frame: standing in from the wall, its faces toward the doors
        // either way, lit round its inner face.
        let inner = THROAT as f32 - 12.0;
        band(
            b,
            32,
            &oct(THROAT as f32),
            zf,
            &oct(inner),
            zf,
            &|_| -Vec3::Z,
            part::ACCENT,
        );
        band(
            b,
            32,
            &oct(inner),
            zb,
            &oct(THROAT as f32),
            zb,
            &|_| Vec3::Z,
            part::ACCENT,
        );
        band(
            b,
            32,
            &oct(inner),
            zf,
            &oct(inner),
            zb,
            &inward,
            part::ACCENT,
        );
        band(
            b,
            32,
            &oct(inner - 0.5),
            zf + 4.0,
            &oct(inner - 0.5),
            zb - 4.0,
            &inward,
            parts::LIGHT,
        );
    }
    // The inner doors' frame, and the neck past them to the end wall.
    let zl = LOCK as f32 - 40.0;
    band_oct(b, sides, THROAT as f32, zl, z1, part::HULL);
    let portal = THROAT as f32 * 0.8;
    band(
        b,
        32,
        &oct(THROAT as f32),
        zl - 1.0,
        &oct(portal),
        zl - 1.0,
        &|_| -Vec3::Z,
        part::DARK,
    );
    band(
        b,
        32,
        &oct(portal + 6.0),
        zl - 1.5,
        &oct(portal),
        zl - 1.5,
        &|_| -Vec3::Z,
        parts::LIGHT,
    );
    band(
        b,
        32,
        &oct(portal),
        zl - 1.0,
        &oct(portal),
        zl + 2.0,
        &inward,
        part::ACCENT,
    );
    band(
        b,
        32,
        &oct(portal),
        zl + 2.0,
        &oct(THROAT as f32),
        zl + 2.0,
        &|_| Vec3::Z,
        part::DARK,
    );
    // The outer doors' frame, seen from inside: between the entrance's round
    // bore and the octagon.
    band(
        b,
        32,
        &|_| THROAT as f32 - 6.0,
        z0 + 0.5,
        &oct(THROAT as f32),
        z0 + 0.5,
        &|_| Vec3::Z,
        part::DARK,
    );
    // The guide strip along the floor.
    let y = -THROAT as f32 + 0.5;
    b.facing(
        [
            Vec3::new(-6.0, y, z0),
            Vec3::new(6.0, y, z0),
            Vec3::new(6.0, y, z1),
            Vec3::new(-6.0, y, z1),
        ],
        Vec3::Y,
        parts::LIGHT,
    );
}

/// The octagon's wall from `z0` to `z1`, seen from inside, a quad a side.
fn band_oct(b: &mut Builder, sides: usize, apothem: f32, z0: f32, z1: f32, part: u8) {
    let corner = apothem / (PI / sides as f32).cos();
    for k in 0..sides {
        let a0 = TAU * (k as f32 - 0.5) / sides as f32;
        let a1 = TAU * (k as f32 + 0.5) / sides as f32;
        let mid = (a0 + a1) * 0.5;
        b.facing(
            [
                round(corner, a0, z0),
                round(corner, a1, z0),
                round(corner, a1, z1),
                round(corner, a0, z1),
            ],
            -Vec3::new(mid.cos(), mid.sin(), 0.0),
            part,
        );
    }
}
