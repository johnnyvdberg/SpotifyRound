//! What orbits a starbase's world (`scene::orbiters`): a ring station, a
//! spire station, a railgun platform and a sensor satellite. Each in metres
//! about its middle, its axis +y (the platform's barrel +z), seen from tens
//! to hundreds of kilometres: few triangles, large ones, and the detail in
//! the shader (`orbit_surface` in `starbase/surface.wesl`).

use glam::Vec3;
use std::f32::consts::TAU;

use super::super::super::models::part;
use super::{Builder, parts};

/// The ring station's ring radius, the spire's mast top and the railgun's
/// muzzle, where their running lights are (`lights`).
pub const STATION_RING: f32 = 2600.0;
pub const SPIRE_TOP: f32 = 3200.0;
pub const MUZZLE: f32 = 2000.0;

impl Builder {
    /// A beam from `a` to `b`, `[w, h]` wide and deep (`h` along `up`): its
    /// top and bottom `cap`, its sides `side`.
    fn beam(&mut self, a: Vec3, b: Vec3, [w, h]: [f32; 2], up: Vec3, side: u8, cap: u8) {
        let along = (b - a).normalize_or(Vec3::X);
        let out = along.cross(up).normalize_or(Vec3::Z) * (w * 0.5);
        let up = out.cross(along).normalize() * (h * 0.5);
        let corner = |p: Vec3, s: f32, t: f32| p + out * s + up * t;
        for (s0, t0, s1, t1, part) in [
            (1.0, -1.0, 1.0, 1.0, side),
            (-1.0, 1.0, -1.0, -1.0, side),
            (1.0, 1.0, -1.0, 1.0, cap),
            (-1.0, -1.0, 1.0, -1.0, cap),
        ] {
            let n = (out * (s0 + s1) + up * (t0 + t1)).normalize();
            self.flat(
                [
                    corner(a, s0, t0),
                    corner(b, s0, t0),
                    corner(b, s1, t1),
                    corner(a, s1, t1),
                ],
                n,
                part,
            );
        }
    }
}

/// A ring station: a hub with a band of windows, a dome over it and a
/// mast, a docking spine below with arms out from it, and a ring of
/// habitat on four spokes.
pub(super) fn station(b: &mut Builder) {
    let y = Vec3::Y;
    b.tube(y * -900.0, y * 900.0, 320.0, 16, part::HULL, true);
    b.tube(y * -220.0, y * 220.0, 340.0, 16, part::WINDOWS, false);
    b.sphere(y * 900.0, 330.0, part::ACCENT);
    b.tube(y * 1200.0, y * 2200.0, 22.0, 6, part::DARK, true);
    b.tube(y * -900.0, y * -1800.0, 130.0, 10, part::HULL, true);
    for k in 0..6 {
        let a = TAU * k as f32 / 6.0;
        let out = Vec3::new(a.cos(), 0.0, a.sin());
        let at = y * (-1300.0 - 160.0 * (k % 2) as f32);
        b.beam(
            at + out * 120.0,
            at + out * 620.0,
            [60.0, 50.0],
            y,
            part::ACCENT,
            part::HULL,
        );
        b.cuboid(
            at + out * 620.0 - Vec3::splat(35.0),
            at + out * 620.0 + Vec3::splat(35.0),
            parts::LIGHT,
        );
    }
    let segments = 36;
    let on_ring = |k: usize| {
        let a = TAU * k as f32 / segments as f32;
        Vec3::new(a.cos(), 0.0, a.sin()) * STATION_RING
    };
    for k in 0..segments {
        b.beam(
            on_ring(k),
            on_ring(k + 1),
            [320.0, 240.0],
            y,
            part::WINDOWS,
            part::HULL,
        );
    }
    for k in 0..4 {
        let a = TAU * (k as f32 + 0.5) / 4.0;
        let out = Vec3::new(a.cos(), 0.0, a.sin());
        b.beam(
            out * 330.0,
            out * (STATION_RING - 150.0),
            [110.0, 110.0],
            y,
            part::ACCENT,
            part::HULL,
        );
    }
}

/// A spire station: a column with decks of windows stacked up it, wide
/// and narrow, a bulb at its foot and a mast on top.
pub(super) fn spire(b: &mut Builder) {
    let y = Vec3::Y;
    b.tube(y * -1800.0, y * 2300.0, 110.0, 12, part::HULL, true);
    for (at, r, thick) in [
        (-1400.0f32, 520.0f32, 140.0f32),
        (-650.0, 950.0, 180.0),
        (150.0, 680.0, 150.0),
        (850.0, 1150.0, 110.0),
        (1550.0, 430.0, 140.0),
    ] {
        b.tube(
            y * (at - thick * 0.5),
            y * (at + thick * 0.5),
            r,
            24,
            part::WINDOWS,
            true,
        );
        b.tube(
            y * (at - thick * 0.5 - 6.0),
            y * (at - thick * 0.5),
            r * 0.9,
            24,
            parts::LIGHT,
            false,
        );
    }
    b.sphere(y * -1900.0, 380.0, part::ACCENT);
    b.tube(y * 2300.0, y * SPIRE_TOP, 18.0, 6, part::DARK, true);
}

/// A railgun platform: an armoured body, two rails out ahead through a
/// run of coils to the muzzle, radiators out either side, turrets on its
/// back and its bridge.
pub(super) fn platform(b: &mut Builder) {
    b.cuboid(
        Vec3::new(-220.0, -140.0, -500.0),
        Vec3::new(220.0, 140.0, 300.0),
        part::HULL,
    );
    b.cuboid(
        Vec3::new(-280.0, -70.0, -450.0),
        Vec3::new(280.0, 70.0, -150.0),
        part::ACCENT,
    );
    b.cuboid(
        Vec3::new(-90.0, 140.0, -470.0),
        Vec3::new(90.0, 200.0, -280.0),
        part::WINDOWS,
    );
    for x in [-60.0f32, 60.0] {
        b.cuboid(
            Vec3::new(x - 18.0, -30.0, 300.0),
            Vec3::new(x + 18.0, 30.0, MUZZLE),
            part::ACCENT,
        );
    }
    let mut z = 380.0;
    while z < MUZZLE - 80.0 {
        b.tube(
            Vec3::Z * z,
            Vec3::Z * (z + 40.0),
            130.0,
            12,
            part::DARK,
            true,
        );
        z += 170.0;
    }
    b.tube(
        Vec3::Z * (MUZZLE - 50.0),
        Vec3::Z * MUZZLE,
        150.0,
        12,
        parts::HAZARD,
        true,
    );
    for side in [-1.0f32, 1.0] {
        let (x0, x1) = (side * 280.0, side * 950.0);
        b.cuboid(
            Vec3::new(x0.min(x1), -4.0, -420.0),
            Vec3::new(x0.max(x1), 4.0, 80.0),
            part::ACCENT,
        );
    }
    for (x, z) in [
        (-150.0f32, -380.0f32),
        (150.0, -380.0),
        (-150.0, 120.0),
        (150.0, 120.0),
    ] {
        let at = Vec3::new(x, 170.0, z);
        b.sphere(at, 55.0, part::ACCENT);
        b.tube(
            at,
            at + Vec3::new(0.0, 15.0, 220.0),
            9.0,
            6,
            part::DARK,
            true,
        );
    }
}

/// A sensor satellite: a bus, two wings of cells, and a dish on a boom
/// (pointed -y, at the world below).
pub(super) fn array(b: &mut Builder) {
    b.cuboid(
        Vec3::new(-40.0, -40.0, -60.0),
        Vec3::new(40.0, 40.0, 60.0),
        part::HULL,
    );
    for side in [-1.0f32, 1.0] {
        let (x0, x1) = (side * 50.0, side * 420.0);
        b.cuboid(
            Vec3::new(x0.min(x1), -2.0, -45.0),
            Vec3::new(x0.max(x1), 2.0, 45.0),
            part::GREEN,
        );
    }
    b.tube(
        Vec3::new(0.0, -40.0, 0.0),
        Vec3::new(0.0, -140.0, 0.0),
        5.0,
        6,
        part::DARK,
        false,
    );
    let sides = 12;
    let (apex, rim, r) = (Vec3::new(0.0, -140.0, 0.0), -180.0, 95.0);
    for k in 0..sides {
        let p = |k: usize| {
            let a = TAU * k as f32 / sides as f32;
            Vec3::new(a.cos() * r, rim, a.sin() * r)
        };
        b.tri([apex, p(k), p(k + 1)], -Vec3::Y, part::ACCENT);
        b.tri([apex, p(k + 1), p(k)], Vec3::Y, part::HULL);
    }
}
