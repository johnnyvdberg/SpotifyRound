//! The bay in the habitat's far end, where the ship docks, and the service
//! arms that hang from the gantry across it.

use glam::Vec3;
use std::f32::consts::PI;

use super::super::super::layout;
use super::super::super::models::part;
use super::super::super::tour::starbase::{BAY_LENGTH, BAY_RADIUS, hab_end};
use super::{Builder, band, parts, round};

/// The service arms: their links' lengths, and their tools'.
pub const UPPER: f32 = 50.0;
pub const LOWER: f32 = 48.0;
pub const TOOL: f32 = 7.0;

/// The bay in the far wall: a hall round the axis, ribs across it, light
/// panels along its ceiling, the control room's windows in its end wall
/// over the bay's number in stripes, berths along its sides; and the
/// gantry the service arms hang from.
pub(super) fn bay(b: &mut Builder) {
    let (z0, z1) = (hab_end() as f32, hab_end() as f32 + BAY_LENGTH as f32);
    let r = BAY_RADIUS as f32;
    let sides = 48;
    let circle = |r: f32| move |_: f32| r;
    let inward = |a: f32| -Vec3::new(a.cos(), a.sin(), 0.0);
    let ribs = 8;
    let span = (z1 - z0) / ribs as f32;
    for k in 0..ribs {
        let za = z0 + span * k as f32;
        let zf = za + span - 10.0;
        band(
            b,
            sides,
            &circle(r),
            za,
            &circle(r),
            zf,
            &inward,
            part::HULL,
        );
        let inner = r - 16.0;
        band(
            b,
            sides,
            &circle(r),
            zf,
            &circle(inner),
            zf,
            &|_| -Vec3::Z,
            part::DARK,
        );
        band(
            b,
            sides,
            &circle(inner),
            zf,
            &circle(inner),
            za + span,
            &inward,
            part::ACCENT,
        );
        band(
            b,
            sides,
            &circle(inner),
            za + span,
            &circle(r),
            za + span,
            &|_| Vec3::Z,
            part::DARK,
        );
    }
    // Light panels along the ceiling, and either side of it.
    for a in [PI / 2.0, PI / 2.0 - 0.55, PI / 2.0 + 0.55] {
        let half = 0.05;
        let rr = r - 1.0;
        b.facing(
            [
                round(rr, a - half, z0 + 10.0),
                round(rr, a + half, z0 + 10.0),
                round(rr, a + half, z1 - 10.0),
                round(rr, a - half, z1 - 10.0),
            ],
            -Vec3::new(a.cos(), a.sin(), 0.0),
            parts::LIGHT,
        );
    }
    // The end wall, the control room's windows across it, its number.
    band(
        b,
        sides,
        &circle(r),
        z1,
        &circle(0.0),
        z1,
        &|_| -Vec3::Z,
        part::HULL,
    );
    let w = 200.0;
    b.facing(
        [
            Vec3::new(-w, 120.0, z1 - 1.0),
            Vec3::new(w, 120.0, z1 - 1.0),
            Vec3::new(w, 170.0, z1 - 1.0),
            Vec3::new(-w, 170.0, z1 - 1.0),
        ],
        -Vec3::Z,
        part::WINDOWS,
    );
    // Pillars of light either side of the bay's door, and its door: a
    // great plate in hazard-striped frame.
    for x in [-150.0f32, -95.0, 95.0, 150.0] {
        b.facing(
            [
                Vec3::new(x - 4.0, -200.0, z1 - 1.0),
                Vec3::new(x + 4.0, -200.0, z1 - 1.0),
                Vec3::new(x + 4.0, 100.0, z1 - 1.0),
                Vec3::new(x - 4.0, 100.0, z1 - 1.0),
            ],
            -Vec3::Z,
            parts::LIGHT,
        );
    }
    b.cuboid(
        Vec3::new(-80.0, -150.0, z1 - 12.0),
        Vec3::new(80.0, 70.0, z1 - 1.0),
        part::ACCENT,
    );
    b.facing(
        [
            Vec3::new(-80.0, -150.0, z1 - 12.5),
            Vec3::new(80.0, -150.0, z1 - 12.5),
            Vec3::new(80.0, -140.0, z1 - 12.5),
            Vec3::new(-80.0, -140.0, z1 - 12.5),
        ],
        -Vec3::Z,
        parts::HAZARD,
    );
    // The berths: platforms down the sides, a ship on each.
    for (x, z) in BERTHS {
        let y = -190.0;
        b.cuboid(
            Vec3::new(x - 55.0, y - 18.0, z - 75.0),
            Vec3::new(x + 55.0, y, z + 75.0),
            part::ACCENT,
        );
        for sz in [-1.0, 1.0] {
            b.facing(
                [
                    Vec3::new(x - 55.0, y + 0.5, z + sz * 70.0),
                    Vec3::new(x + 55.0, y + 0.5, z + sz * 70.0),
                    Vec3::new(x + 55.0, y + 0.5, z + sz * 74.0),
                    Vec3::new(x - 55.0, y + 0.5, z + sz * 74.0),
                ],
                Vec3::Y,
                parts::LIGHT,
            );
        }
        // Its pillar to the bay's floor.
        b.cuboid(
            Vec3::new(x - 12.0, -(r * r - x * x).max(0.0).sqrt() - 5.0, z - 12.0),
            Vec3::new(x + 12.0, y - 18.0, z + 12.0),
            part::DARK,
        );
    }
    // The gantry over the cradle, across the bay.
    let (y, z) = GANTRY;
    let reach = (r * r - y * y).sqrt();
    b.girder(
        Vec3::new(-reach, y, z),
        Vec3::new(reach, y, z),
        14.0,
        10.0,
        -Vec3::Y,
        part::ACCENT,
        parts::HAZARD,
    );
}

/// The bay's berths: across and along, metres (the ship in each is
/// `scene`'s).
pub const BERTHS: [(f32, f32); 4] = [
    (-170.0, END + 150.0),
    (170.0, END + 190.0),
    (-170.0, END + 370.0),
    (170.0, END + 400.0),
];
/// The gantry: how high and how deep it crosses the bay.
pub const GANTRY: (f32, f32) = (36.0, END + 250.0 + 85.0);
const END: f32 = layout::BASE_HAB_END as f32;

/// A tool head, along +z from its root: a welder (0) with its glowing
/// tip, a fuel coupler (1) in hazard stripes, a scanner (2) with its bar.
pub(super) fn head(b: &mut Builder, tool: u32) {
    b.tube(Vec3::ZERO, Vec3::Z * 3.5, 1.6, 14, part::ACCENT, true);
    match tool {
        0 => {
            b.tube(Vec3::Z * 3.5, Vec3::Z * 6.0, 0.9, 10, part::DARK, true);
            b.tube(Vec3::Z * 6.0, Vec3::Z * TOOL, 0.35, 8, parts::LIGHT, true);
        }
        1 => {
            b.tube(Vec3::Z * 3.5, Vec3::Z * TOOL, 1.4, 14, parts::HAZARD, true);
        }
        _ => {
            b.tube(
                Vec3::new(-5.0, 0.0, 5.0),
                Vec3::new(5.0, 0.0, 5.0),
                0.8,
                10,
                parts::LIGHT,
                true,
            );
        }
    }
}
