//! The starbase as meshes (`models::Key::Base`), built from flat quads and
//! smooth tubes rather than distance fields, in the base's own frame
//! (metres; the mouth at the origin, +z in, +y up):
//!
//! - outside, the dock: a stepped crater sunk into the plating, a rampart
//!   round it with control towers, spokes of chase lights running down to
//!   the collar round the outer doors;
//! - the doors' leaves, the airlock between them, its ring frames lit;
//! - the habitat: its two end walls, and its city, a band of it a piece
//!   (`city`), real buildings on the curved ground with streets between,
//!   and the light troughs between the bands;
//! - the bay in the far end wall, and the service arms' links, joints and
//!   tool heads, round in section.
//!
//! Every surface faces the way it is seen from and is wound
//! counter-clockwise from that side, as every model is (the pipeline culls
//! the other). A piece is placed at scale 1; the city's bands are turned
//! about the axis and moved along it.

use glam::Vec3;
use std::f32::consts::{PI, TAU};

use super::layout;
use super::models::{Mesh, ShipVertex, part};
use super::tour::starbase::{
    BAY_LENGTH, BAY_RADIUS, DOCK, DOOR, HAB_RADIUS, HAB_START, LOCK, THROAT, hab_end,
};

/// The base's pieces (`Key::Base { piece }`).
pub mod piece {
    pub const DOCK: u32 = 0;
    pub const OUTER_LEAF: u32 = 1;
    pub const AIRLOCK: u32 = 2;
    pub const INNER_LEAF: u32 = 3;
    pub const NEAR_WALL: u32 = 4;
    pub const FAR_WALL: u32 = 5;
    pub const BAY: u32 = 6;
    pub const UPPER: u32 = 7;
    pub const LOWER: u32 = 8;
    pub const JOINT: u32 = 9;
    pub const WELDER: u32 = 10;
    pub const COUPLER: u32 = 11;
    pub const SCANNER: u32 = 12;
    /// The city's bands: `CITY + variant * 2 + lod`.
    pub const CITY: u32 = 13;
    /// In orbit round the base: a ring station, a spire station, a
    /// railgun platform, a sensor satellite.
    pub const STATION: u32 = CITY + 2 * super::CITY_VARIANTS;
    pub const SPIRE: u32 = STATION + 1;
    pub const PLATFORM: u32 = STATION + 2;
    pub const ARRAY: u32 = STATION + 3;
    pub const COUNT: u32 = STATION + 4;
}

/// Parts of the base's own, after `models::part`'s (`base_surface`).
pub mod parts {
    /// A light strip or panel, lit by itself.
    pub const LIGHT: u8 = 11;
    /// Yellow and black stripes.
    pub const HAZARD: u8 = 12;
    /// A building's walls and windows (its style in the vertex's first byte).
    pub const FACADE: u8 = 13;
    /// A roof.
    pub const ROOF: u8 = 14;
    /// The city's ground: streets, lamps and traffic, squares, parks.
    pub const GROUND: u8 = 15;
    /// A light trough.
    pub const SUN: u8 = 16;
    /// The dock's chase lights, running in to the doors.
    pub const CHASE: u8 = 17;
    /// A red light on a mast, blinking.
    pub const BEACON: u8 = 18;
    /// Solar cells: deep blue in a grid.
    pub const SOLAR: u8 = 19;
}

/// Bands of city a variant, and how long each piece is.
pub const CITY_VARIANTS: u32 = 4;
pub const CITY_LENGTH: f32 = 750.0;
/// Pieces along the habitat.
#[cfg(test)]
pub const CITY_RINGS: u32 = (super::tour::starbase::HAB_LENGTH as f32 / CITY_LENGTH) as u32;
/// The light troughs: half their width (metres round the wall), and how
/// deep they are sunk.
pub const TROUGH: f32 = layout::BASE_TROUGH as f32;
const TROUGH_DEPTH: f32 = 25.0;
/// The city's blocks: how far apart round the wall and along it, and how
/// wide their streets are.
pub const BLOCK_ROUND: f32 = layout::BASE_BLOCK_ROUND as f32;
pub const BLOCK_ALONG: f32 = layout::BASE_BLOCK_ALONG as f32;
pub const STREET_ROUND: f32 = layout::BASE_STREET_ROUND as f32;
pub const STREET_ALONG: f32 = layout::BASE_STREET_ALONG as f32;
/// The service arms: their links' lengths, and their tools'.
pub const UPPER: f32 = 50.0;
pub const LOWER: f32 = 48.0;
pub const TOOL: f32 = 7.0;

struct Builder {
    vertices: Vec<ShipVertex>,
    indices: Vec<u32>,
    /// The first byte of the vertices made now: a building's style.
    style: u8,
}

impl Builder {
    fn new() -> Self {
        Builder {
            vertices: Vec::new(),
            indices: Vec::new(),
            style: 255,
        }
    }

    fn vertex(&mut self, p: Vec3, n: Vec3, part: u8) -> u32 {
        self.vertices.push(ShipVertex {
            position: p.to_array(),
            normal: n.normalize_or(Vec3::Z).to_array(),
            extra: [self.style, part, 0, 255],
        });
        self.vertices.len() as u32 - 1
    }

    /// A quad through `q` in order round it, seen from the side its
    /// corners' normals `n` point to.
    fn quad(&mut self, q: [Vec3; 4], n: [Vec3; 4], part: u8) {
        let face = (q[1] - q[0]).cross(q[2] - q[0]) + (q[2] - q[0]).cross(q[3] - q[0]);
        let toward = n[0] + n[1] + n[2] + n[3];
        let v = [0, 1, 2, 3].map(|k| self.vertex(q[k], n[k], part));
        let order = if face.dot(toward) >= 0.0 {
            [0, 1, 2, 0, 2, 3]
        } else {
            [0, 2, 1, 0, 3, 2]
        };
        self.indices.extend(order.map(|k| v[k]));
    }

    /// A flat triangle seen from the side `toward` points to.
    fn tri(&mut self, t: [Vec3; 3], toward: Vec3, part: u8) {
        let mut n = (t[1] - t[0]).cross(t[2] - t[0]);
        let flip = n.dot(toward) < 0.0;
        if flip {
            n = -n;
        }
        let v = t.map(|p| self.vertex(p, n, part));
        self.indices.extend(if flip { [v[0], v[2], v[1]] } else { v });
    }

    /// A flat quad seen from the side `toward` points to.
    fn flat(&mut self, q: [Vec3; 4], toward: Vec3, part: u8) {
        let mut n = (q[1] - q[0]).cross(q[2] - q[0]) + (q[2] - q[0]).cross(q[3] - q[0]);
        if n.dot(toward) < 0.0 {
            n = -n;
        }
        self.quad(q, [n.normalize_or(toward); 4], part);
    }

    /// A box with corners `c` (the four of its bottom, then the four of its
    /// top above them, in order round it): its sides and top, seen from
    /// outside; its bottom too if `bottom`.
    fn block(&mut self, c: [Vec3; 8], wall: u8, top: u8, bottom: bool) {
        let middle = c.iter().copied().sum::<Vec3>() / 8.0;
        for k in 0..4 {
            let j = (k + 1) % 4;
            let q = [c[k], c[j], c[j + 4], c[k + 4]];
            let out = (q[0] + q[1] + q[2] + q[3]) / 4.0 - middle;
            self.flat(q, out, wall);
        }
        let up = (c[4] + c[5] + c[6] + c[7]) / 4.0 - middle;
        self.flat([c[4], c[5], c[6], c[7]], up, top);
        if bottom {
            self.flat([c[0], c[1], c[2], c[3]], -up, wall);
        }
    }

    /// An axis-aligned box from `lo` to `hi`, every face.
    fn cuboid(&mut self, lo: Vec3, hi: Vec3, part: u8) {
        let c = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
        let (a, b) = (lo, hi);
        self.block(
            [
                c(a.x, a.y, a.z),
                c(b.x, a.y, a.z),
                c(b.x, b.y, a.z),
                c(a.x, b.y, a.z),
                c(a.x, a.y, b.z),
                c(b.x, a.y, b.z),
                c(b.x, b.y, b.z),
                c(a.x, b.y, b.z),
            ],
            part,
            part,
            true,
        );
    }

    /// A beam of `w` by `h` from `a` to `b`, `up` its height's way; the
    /// face toward `up` in part `top`.
    fn beam(&mut self, a: Vec3, b: Vec3, w: f32, h: f32, up: Vec3, side: u8, top: u8) {
        let along = (b - a).normalize();
        let across = along.cross(up).normalize() * (w * 0.5);
        let up = across.cross(along).normalize() * (h * 0.5);
        let at = |p: Vec3, s: f32, t: f32| p + across * s + up * t;
        let c = [
            at(a, -1.0, -1.0),
            at(a, 1.0, -1.0),
            at(a, 1.0, 1.0),
            at(a, -1.0, 1.0),
            at(b, -1.0, -1.0),
            at(b, 1.0, -1.0),
            at(b, 1.0, 1.0),
            at(b, -1.0, 1.0),
        ];
        let middle = (a + b) * 0.5;
        for (k, part) in [(0usize, side), (1, side), (2, top), (3, side)] {
            let j = (k + 1) % 4;
            let q = [c[k], c[j], c[j + 4], c[k + 4]];
            let out = (q[0] + q[1] + q[2] + q[3]) / 4.0 - middle;
            self.flat(q, out, part);
        }
        self.flat([c[0], c[1], c[2], c[3]], -along, side);
        self.flat([c[4], c[5], c[6], c[7]], along, side);
    }

    /// A tube round the line from `a` to `b`, radius `r`, `sides` round,
    /// shaded smooth; its ends closed if `caps`.
    fn tube(&mut self, a: Vec3, b: Vec3, r: f32, sides: usize, part: u8, caps: bool) {
        let along = (b - a).normalize();
        let e1 = along.any_orthonormal_vector();
        let e2 = along.cross(e1);
        let ring = |k: usize| {
            let t = TAU * k as f32 / sides as f32;
            e1 * t.cos() + e2 * t.sin()
        };
        for k in 0..sides {
            let (n0, n1) = (ring(k), ring(k + 1));
            self.quad(
                [a + n0 * r, a + n1 * r, b + n1 * r, b + n0 * r],
                [n0, n1, n1, n0],
                part,
            );
        }
        if caps {
            for (c, n) in [(a, -along), (b, along)] {
                let centre = self.vertex(c, n, part);
                for k in 0..sides {
                    let p0 = self.vertex(c + ring(k) * r, n, part);
                    let p1 = self.vertex(c + ring(k + 1) * r, n, part);
                    let face = (ring(k) * r).cross(ring(k + 1) * r);
                    if face.dot(n) >= 0.0 {
                        self.indices.extend([centre, p0, p1]);
                    } else {
                        self.indices.extend([centre, p1, p0]);
                    }
                }
            }
        }
    }

    /// A sphere at `c`, radius `r`, shaded smooth.
    fn sphere(&mut self, c: Vec3, r: f32, part: u8) {
        let (rows, cols) = (8usize, 12usize);
        let at = |i: usize, j: usize| {
            let lat = PI * i as f32 / rows as f32 - PI / 2.0;
            let lon = TAU * j as f32 / cols as f32;
            Vec3::new(lat.cos() * lon.cos(), lat.sin(), lat.cos() * lon.sin())
        };
        for i in 0..rows {
            for j in 0..cols {
                let n = [at(i, j), at(i, j + 1), at(i + 1, j + 1), at(i + 1, j)];
                self.quad(n.map(|n| c + n * r), n, part);
            }
        }
    }

    fn mesh(self) -> Mesh {
        Mesh {
            vertices: self.vertices,
            indices: self.indices,
        }
    }
}

/// Round the axis: the point at radius `r`, angle `a`, depth `z`.
fn round(r: f32, a: f32, z: f32) -> Vec3 {
    Vec3::new(r * a.cos(), r * a.sin(), z)
}

/// The airlock's octagon: how far from the axis its wall is at angle `a`,
/// for an apothem of `apothem` (flat sides facing up, down and to the
/// sides).
fn octagon(apothem: f32, a: f32) -> f32 {
    let sector = PI / 4.0;
    let off = (a + sector * 0.5).rem_euclid(sector) - sector * 0.5;
    apothem / off.cos()
}

/// A ring of quads between two outlines round the axis (`r0` at `z0` and
/// `r1` at `z1`, each a radius by angle), `sides` round, seen from the side
/// `toward` (by angle) points to.
fn band(
    b: &mut Builder,
    sides: usize,
    r0: &dyn Fn(f32) -> f32,
    z0: f32,
    r1: &dyn Fn(f32) -> f32,
    z1: f32,
    toward: &dyn Fn(f32) -> Vec3,
    part: u8,
) {
    for k in 0..sides {
        let (a0, a1) = (TAU * k as f32 / sides as f32, TAU * (k + 1) as f32 / sides as f32);
        let q = [
            round(r0(a0), a0, z0),
            round(r0(a1), a1, z0),
            round(r1(a1), a1, z1),
            round(r1(a0), a0, z1),
        ];
        b.flat(q, toward((a0 + a1) * 0.5), part);
    }
}

/// The mesh of piece `piece` (`piece::*`).
pub fn mesh(piece: u32) -> Mesh {
    let mut b = Builder::new();
    match piece {
        piece::DOCK => dock(&mut b),
        piece::OUTER_LEAF => outer_leaf(&mut b),
        piece::AIRLOCK => airlock(&mut b),
        piece::INNER_LEAF => inner_leaf(&mut b),
        piece::NEAR_WALL => end_wall(&mut b, false),
        piece::FAR_WALL => end_wall(&mut b, true),
        piece::BAY => bay(&mut b),
        piece::UPPER => b.tube(Vec3::ZERO, Vec3::Z * UPPER, 1.5, 16, part::HULL, false),
        piece::LOWER => b.tube(Vec3::ZERO, Vec3::Z * LOWER, 1.2, 16, part::HULL, false),
        piece::JOINT => b.sphere(Vec3::ZERO, 2.2, part::ACCENT),
        piece::WELDER | piece::COUPLER | piece::SCANNER => head(&mut b, piece - piece::WELDER),
        piece::STATION => station(&mut b),
        piece::SPIRE => spire(&mut b),
        piece::PLATFORM => platform(&mut b),
        piece::ARRAY => array(&mut b),
        p => {
            let k = p - piece::CITY;
            city(&mut b, k / 2, k % 2);
        }
    }
    b.mesh()
}

// ---------------------------------------------------------------------------
// In orbit round the base. Each in metres about its middle, its axis +y
// (the platform's barrel +z).
// ---------------------------------------------------------------------------

/// The radius of the ring station's ring, and where on the structures their
/// running lights are (`interior::effects`).
pub const STATION_RING: f32 = 2600.0;
pub const SPIRE_TOP: f32 = 3200.0;
pub const MUZZLE: f32 = 2000.0;

/// A ring station: a hub with a band of windows, a dome over it and a
/// mast, a docking spine below with arms out from it, and a ring of
/// habitat on four spokes.
fn station(b: &mut Builder) {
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
        b.beam(at + out * 120.0, at + out * 620.0, 60.0, 50.0, y, part::ACCENT, part::HULL);
        b.cuboid(at + out * 620.0 - Vec3::splat(35.0), at + out * 620.0 + Vec3::splat(35.0), parts::LIGHT);
    }
    let segments = 36;
    let r = STATION_RING;
    let on_ring = |k: usize| {
        let a = TAU * k as f32 / segments as f32;
        Vec3::new(a.cos(), 0.0, a.sin()) * r
    };
    for k in 0..segments {
        b.beam(on_ring(k), on_ring(k + 1), 320.0, 240.0, y, part::WINDOWS, part::HULL);
    }
    for k in 0..4 {
        let a = TAU * (k as f32 + 0.5) / 4.0;
        let out = Vec3::new(a.cos(), 0.0, a.sin());
        b.beam(out * 330.0, out * (r - 150.0), 110.0, 110.0, y, part::ACCENT, part::HULL);
    }
}

/// A spire station: a column with decks of windows stacked up it, wide
/// and narrow, a bulb at its foot and a mast on top.
fn spire(b: &mut Builder) {
    let y = Vec3::Y;
    b.tube(y * -1800.0, y * 2300.0, 110.0, 12, part::HULL, true);
    for (at, r, thick) in [
        (-1400.0f32, 520.0f32, 140.0f32),
        (-650.0, 950.0, 180.0),
        (150.0, 680.0, 150.0),
        (850.0, 1150.0, 110.0),
        (1550.0, 430.0, 140.0),
    ] {
        b.tube(y * (at - thick * 0.5), y * (at + thick * 0.5), r, 24, part::WINDOWS, true);
        b.tube(y * (at - thick * 0.5 - 6.0), y * (at - thick * 0.5), r * 0.9, 24, parts::LIGHT, false);
    }
    b.sphere(y * -1900.0, 380.0, part::ACCENT);
    b.tube(y * 2300.0, y * SPIRE_TOP, 18.0, 6, part::DARK, true);
}

/// A railgun platform: an armoured body, two rails out ahead through a
/// run of coils to the muzzle, radiators out either side, turrets on its
/// back and its bridge.
fn platform(b: &mut Builder) {
    b.cuboid(Vec3::new(-220.0, -140.0, -500.0), Vec3::new(220.0, 140.0, 300.0), part::HULL);
    b.cuboid(Vec3::new(-280.0, -70.0, -450.0), Vec3::new(280.0, 70.0, -150.0), part::ACCENT);
    b.cuboid(Vec3::new(-90.0, 140.0, -470.0), Vec3::new(90.0, 200.0, -280.0), part::WINDOWS);
    for x in [-60.0f32, 60.0] {
        b.cuboid(Vec3::new(x - 18.0, -30.0, 300.0), Vec3::new(x + 18.0, 30.0, MUZZLE), part::ACCENT);
    }
    let mut z = 380.0;
    while z < MUZZLE - 80.0 {
        b.tube(Vec3::Z * z, Vec3::Z * (z + 40.0), 130.0, 12, part::DARK, true);
        z += 170.0;
    }
    b.tube(Vec3::Z * (MUZZLE - 50.0), Vec3::Z * MUZZLE, 150.0, 12, parts::HAZARD, true);
    for side in [-1.0f32, 1.0] {
        b.cuboid(
            Vec3::new(side * 280.0, -4.0, -420.0).min(Vec3::new(side * 950.0, 4.0, 80.0)),
            Vec3::new(side * 280.0, -4.0, -420.0).max(Vec3::new(side * 950.0, 4.0, 80.0)),
            part::ACCENT,
        );
    }
    for (x, z) in [(-150.0f32, -380.0f32), (150.0, -380.0), (-150.0, 120.0), (150.0, 120.0)] {
        let at = Vec3::new(x, 170.0, z);
        b.sphere(at, 55.0, part::ACCENT);
        b.tube(at, at + Vec3::new(0.0, 15.0, 220.0), 9.0, 6, part::DARK, true);
    }
}

/// A sensor satellite: a bus, two wings of cells, and a dish on a boom
/// (pointed -y, at the base below).
fn array(b: &mut Builder) {
    b.cuboid(Vec3::new(-40.0, -40.0, -60.0), Vec3::new(40.0, 40.0, 60.0), part::HULL);
    for side in [-1.0f32, 1.0] {
        let (x0, x1) = (side * 50.0, side * 420.0);
        b.cuboid(
            Vec3::new(x0.min(x1), -2.0, -45.0),
            Vec3::new(x0.max(x1), 2.0, 45.0),
            parts::SOLAR,
        );
    }
    b.tube(Vec3::new(0.0, -40.0, 0.0), Vec3::new(0.0, -140.0, 0.0), 5.0, 6, part::DARK, false);
    let sides = 12;
    let (apex, rim, r) = (Vec3::new(0.0, -140.0, 0.0), -180.0, 95.0);
    for k in 0..sides {
        let p = |k: usize| {
            let a = TAU * k as f32 / sides as f32;
            Vec3::new(a.cos() * r, rim, a.sin() * r)
        };
        b.tri([apex, p(k), p(k + 1)], -Vec3::Y, part::ACCENT);
        b.tri([apex, p(k), p(k + 1)], Vec3::Y, part::HULL);
    }
}

// ---------------------------------------------------------------------------
// Outside: the dock.
// ---------------------------------------------------------------------------

/// The dock's terraces, out to in: each a ring from one radius to the next
/// at a depth, the step down to the next facing the axis, lit windows in
/// it. The last ends at the collar round the doors.
const TERRACES: [(f32, f32); 6] = [
    (4650.0, 40.0),
    (3700.0, 120.0),
    (2800.0, 205.0),
    (1900.0, 290.0),
    (1150.0, 370.0),
    (620.0, DOOR as f32),
];
/// The rampart round the dock: how high it stands out of the plating
/// (toward -z), and how thick it is.
const RAMPART: f32 = 260.0;
const RAMPART_THICK: f32 = 150.0;
/// The spokes from the rampart down to the collar.
pub const SPOKES: usize = 8;

/// A spoke's ends: on the rampart and at the collar.
pub fn spoke(k: usize) -> (Vec3, Vec3) {
    let a = TAU * (k as f32 + 0.5) / SPOKES as f32;
    (
        round(DOCK as f32 - RAMPART_THICK * 0.5, a, -RAMPART),
        round(TERRACES[5].0 + 40.0, a, DOOR as f32 - 25.0),
    )
}

/// Where the rampart's towers stand: on it, between the spokes; and their
/// height.
pub fn tower(k: usize) -> (Vec3, f32) {
    let a = TAU * k as f32 / SPOKES as f32;
    (
        round(DOCK as f32 - RAMPART_THICK * 0.5, a, -RAMPART),
        if k % 2 == 0 { 420.0 } else { 260.0 },
    )
}

fn dock(b: &mut Builder) {
    let sides = 64;
    let circle = |r: f32| move |_: f32| r;
    let inward = |a: f32| -Vec3::new(a.cos(), a.sin(), 0.0);
    let outward = |a: f32| Vec3::new(a.cos(), a.sin(), 0.0);
    let space = |_: f32| -Vec3::Z;
    let dock = DOCK as f32;
    // The rampart: its outer face down to the plating, its top, its inner
    // face down to the first terrace, windows in a band along it.
    band(b, sides, &circle(dock), 0.0, &circle(dock), -RAMPART, &outward, part::HULL);
    band(
        b,
        sides,
        &circle(dock),
        -RAMPART,
        &circle(dock - RAMPART_THICK),
        -RAMPART,
        &space,
        part::ACCENT,
    );
    let inner = dock - RAMPART_THICK;
    let first = TERRACES[0].1;
    band(b, sides, &circle(inner), -RAMPART, &circle(inner), -RAMPART * 0.35, &inward, part::HULL);
    band(b, sides, &circle(inner), -RAMPART * 0.35, &circle(inner), first, &inward, part::WINDOWS);
    // The terraces and the steps between them.
    let mut outer = inner;
    for (k, &(r, z)) in TERRACES.iter().enumerate() {
        let last = k + 1 == TERRACES.len();
        let next_r = if last { 0.0 } else { r };
        let floor = if k % 2 == 0 { part::HULL } else { part::ACCENT };
        if last {
            // The collar: from the last step in to the doors' octagon.
            let oct = |a: f32| octagon(THROAT as f32 * 1.02, a);
            band(b, sides, &circle(outer), z, &oct, z, &space, part::DARK);
            // A ring of light round the doors, and hazard stripes outside it.
            let lit0 = |a: f32| octagon(THROAT as f32 * 1.12, a);
            let lit1 = |a: f32| octagon(THROAT as f32 * 1.2, a);
            let haz1 = |a: f32| octagon(THROAT as f32 * 1.45, a);
            band(b, sides, &lit1, z - 1.0, &lit0, z - 1.0, &space, parts::LIGHT);
            band(b, sides, &haz1, z - 1.0, &lit1, z - 1.0, &space, parts::HAZARD);
        } else {
            band(b, sides, &circle(outer), z, &circle(next_r), z, &space, floor);
            // A strip of lights along the terrace's lip.
            band(
                b,
                sides,
                &circle(next_r + 14.0),
                z - 0.5,
                &circle(next_r + 6.0),
                z - 0.5,
                &space,
                parts::LIGHT,
            );
        }
        let (nr, nz) = if last {
            break;
        } else {
            TERRACES[k + 1]
        };
        let _ = nr;
        // The step down to the next terrace, facing the axis: windows in
        // its upper part, plating below.
        let mid = z + (nz - z) * 0.55;
        band(b, sides, &circle(r), z, &circle(r), mid, &inward, part::WINDOWS);
        band(b, sides, &circle(r), mid, &circle(r), nz, &inward, part::HULL);
        outer = r;
    }
    // The spokes: beams from the rampart to the collar, their chase lights
    // along the top.
    for k in 0..SPOKES {
        let (a, c) = spoke(k);
        let up = -Vec3::Z;
        b.beam(a, c, 70.0, 50.0, up, part::ACCENT, part::DARK);
        let along = (c - a).normalize();
        let across = along.cross(up).normalize();
        let lift = across.cross(along).normalize() * 25.5;
        let w = across * 9.0;
        b.flat(
            [a + lift - w, a + lift + w, c + lift + w, c + lift - w],
            lift,
            parts::CHASE,
        );
    }
    // The towers on the rampart: control rooms lit, a mast on the tallest.
    for k in 0..SPOKES {
        let (at, h) = tower(k);
        let a = TAU * k as f32 / SPOKES as f32;
        let r = Vec3::new(a.cos(), a.sin(), 0.0);
        let s = r.cross(Vec3::Z);
        let foot = |w: f32, d: f32, z: f32| {
            [
                at + s * -w + r * -d + Vec3::Z * z,
                at + s * w + r * -d + Vec3::Z * z,
                at + s * w + r * d + Vec3::Z * z,
                at + s * -w + r * d + Vec3::Z * z,
            ]
        };
        let base = foot(90.0, 70.0, 0.0);
        let top = foot(90.0, 70.0, -h);
        b.block([base[0], base[1], base[2], base[3], top[0], top[1], top[2], top[3]], part::WINDOWS, part::DARK, false);
        let cab = foot(60.0, 50.0, -h);
        let cap = foot(60.0, 50.0, -h - 60.0);
        b.block([cab[0], cab[1], cab[2], cab[3], cap[0], cap[1], cap[2], cap[3]], part::HULL, part::ACCENT, false);
        if k % 2 == 0 {
            b.beam(at - Vec3::Z * (h + 60.0), at - Vec3::Z * (h + 260.0), 6.0, 6.0, r, part::DARK, part::DARK);
        }
    }
}

/// An outer door's leaf: the right half of the doors, a slab across the
/// octagon from the middle out, behind the collar; the other is this
/// turned about the axis. Hazard stripes along the edge where they meet.
fn outer_leaf(b: &mut Builder) {
    let r = THROAT as f32 * 1.12;
    let z = DOOR as f32;
    b.cuboid(Vec3::new(0.0, -r, z + 2.0), Vec3::new(r, r, z + 36.0), part::ACCENT);
    b.flat(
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
fn inner_leaf(b: &mut Builder) {
    let r = THROAT as f32;
    let z = LOCK as f32;
    b.cuboid(Vec3::new(-r, 0.0, z - 36.0), Vec3::new(r, r, z), part::ACCENT);
    b.flat(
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
        b.flat(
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
fn airlock(b: &mut Builder) {
    let (z0, z1) = (DOOR as f32, HAB_START as f32);
    let wall = |a: f32| octagon(THROAT as f32, a);
    let inward = |a: f32| -Vec3::new(a.cos(), a.sin(), 0.0);
    let sides = 8;
    // The octagon with its corners on the divisions: a turn of half a side.
    let oct = |apothem: f32| move |a: f32| octagon(apothem, a);
    let _ = wall;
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
        band(b, 32, &oct(THROAT as f32), zf, &oct(inner), zf, &|_| -Vec3::Z, part::ACCENT);
        band(b, 32, &oct(inner), zb, &oct(THROAT as f32), zb, &|_| Vec3::Z, part::ACCENT);
        band(b, 32, &oct(inner), zf, &oct(inner), zb, &inward, part::ACCENT);
        band(b, 32, &oct(inner - 0.5), zf + 4.0, &oct(inner - 0.5), zb - 4.0, &inward, parts::LIGHT);
    }
    // The inner doors' frame, and the neck past them to the end wall.
    let zl = LOCK as f32 - 40.0;
    band_oct(b, sides, THROAT as f32, zl, z1, part::HULL);
    let portal = THROAT as f32 * 0.8;
    band(b, 32, &oct(THROAT as f32), zl - 1.0, &oct(portal), zl - 1.0, &|_| -Vec3::Z, part::DARK);
    band(b, 32, &oct(portal + 6.0), zl - 1.5, &oct(portal), zl - 1.5, &|_| -Vec3::Z, parts::LIGHT);
    band(b, 32, &oct(portal), zl - 1.0, &oct(portal), zl + 2.0, &inward, part::ACCENT);
    band(b, 32, &oct(portal), zl + 2.0, &oct(THROAT as f32), zl + 2.0, &|_| Vec3::Z, part::DARK);
    // The guide strip along the floor.
    let y = -THROAT as f32 + 0.5;
    b.flat(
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
        b.flat(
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

/// One of the habitat's end walls, seen from inside it: the near one
/// round the airlock's mouth, or the far one round the bay's. Rings of
/// terraces stepping out from the wall toward the middle, windows in their
/// faces, lights along their lips, ribs out to the city's edge.
fn end_wall(b: &mut Builder, far: bool) {
    let sides = 96;
    let (z, sense) = if far {
        (hab_end() as f32, -1.0)
    } else {
        (HAB_START as f32, 1.0)
    };
    let toward = Vec3::Z * sense;
    let hole: Box<dyn Fn(f32) -> f32> = if far {
        Box::new(|_| BAY_RADIUS as f32)
    } else {
        Box::new(|a| octagon(THROAT as f32, a))
    };
    let rings: [(f32, f32); 5] = [
        (if far { BAY_RADIUS as f32 + 80.0 } else { THROAT as f32 + 90.0 }, 60.0),
        (620.0, 40.0),
        (900.0, 22.0),
        (1180.0, 8.0),
        (HAB_RADIUS as f32, 0.0),
    ];
    let circle = |r: f32| move |_: f32| r;
    let outward = |a: f32| Vec3::new(a.cos(), a.sin(), 0.0);
    // The lip round the hole, lit.
    let (r0, h0) = rings[0];
    band(b, sides, &hole, z + sense * h0, &circle(r0), z + sense * h0, &|_| toward, part::DARK);
    band(
        b,
        sides,
        &|a| hole(a) + 6.0,
        z + sense * (h0 + 0.5),
        &|a| hole(a) + 18.0,
        z + sense * (h0 + 0.5),
        &|_| toward,
        parts::LIGHT,
    );
    // The hole's throat back to the wall.
    band(b, sides, &hole, z, &hole, z + sense * h0, &|a| -outward(a), part::ACCENT);
    for k in 0..rings.len() - 1 {
        let (r, h) = rings[k];
        let (rn, hn) = rings[k + 1];
        // The step's face, out toward the city, and the terrace beyond it.
        band(b, sides, &circle(r), z + sense * h, &circle(r), z + sense * hn, &outward, part::WINDOWS);
        // The terrace: a city's worth of windows in the wall itself.
        band(b, sides, &circle(r), z + sense * hn, &circle(rn), z + sense * hn, &|_| toward, part::WINDOWS);
        band(
            b,
            sides,
            &circle(r + 4.0),
            z + sense * (hn + 0.5),
            &circle(r + 12.0),
            z + sense * (hn + 0.5),
            &|_| toward,
            parts::LIGHT,
        );
    }
    // The light troughs go on up the wall to the hole: strips of light
    // down every terrace and step.
    let troughs = [-PI / 6.0, PI / 2.0, 7.0 * PI / 6.0];
    let half = TROUGH * 0.5;
    for &t in &troughs {
        for k in 0..rings.len() - 1 {
            let (r, h) = rings[k];
            let (rn, hn) = rings[k + 1];
            let zt = z + sense * (hn + 0.7);
            let at = |rr: f32, side: f32, zz: f32| round(rr, t + side * half / rr, zz);
            b.flat([at(r, -1.0, zt), at(rn, -1.0, zt), at(rn, 1.0, zt), at(r, 1.0, zt)], toward, parts::SUN);
            if h > hn {
                let out = Vec3::new(t.cos(), t.sin(), 0.0);
                let zr = |hh: f32| z + sense * hh;
                b.flat(
                    [at(r + 0.7, -1.0, zr(h)), at(r + 0.7, 1.0, zr(h)), at(r + 0.7, 1.0, zr(hn)), at(r + 0.7, -1.0, zr(hn))],
                    out,
                    parts::SUN,
                );
            }
        }
    }
    // Ribs from the terraces out to the city, either side of each trough.
    let ribs = troughs.iter().flat_map(|&t| [t - 0.16, t + 0.16]).collect::<Vec<_>>();
    for &a in &ribs {
        let r = Vec3::new(a.cos(), a.sin(), 0.0);
        let from = r * rings[1].0 + Vec3::Z * (z + sense * rings[1].1);
        let to = r * (HAB_RADIUS as f32 - 5.0) + Vec3::Z * z;
        b.beam(from, to, 24.0, 40.0, toward, part::ACCENT, part::HULL);
    }
    // Buildings standing out of the terraces into the habitat, between
    // the troughs, each of its own height and build (styles 205 on: the
    // shader measures their height out from the wall).
    let mut seed = if far { 7000 } else { 3000 };
    for k in 1..rings.len() - 1 {
        let (r, _) = rings[k];
        let (rn, hn) = rings[k + 1];
        let ring_r = (r + rn) * 0.5;
        let depth = (rn - r - 50.0).min(90.0);
        let count = (TAU * ring_r / 95.0) as usize;
        for j in 0..count {
            seed += 1;
            let a = TAU * (j as f32 + 0.5) / count as f32;
            let clear = troughs.iter().chain(ribs.iter()).all(|&t| {
                let d = (a - t).rem_euclid(TAU);
                d.min(TAU - d) * ring_r > half + 35.0
            });
            if !clear || hash(seed, 1, 9) < 0.15 {
                continue;
            }
            let tall = 18.0 + 120.0 * hash(seed, 2, 9).powi(2) * (1.0 - 0.5 * (k as f32 - 1.0) / 2.0);
            let wide = 45.0 + 30.0 * hash(seed, 3, 9);
            let deep = depth * (0.6 + 0.4 * hash(seed, 4, 9));
            let rc = ring_r + (hash(seed, 5, 9) - 0.5) * (rn - r - deep - 20.0).max(0.0);
            let (z0, z1) = (z + sense * (hn - 2.0), z + sense * (hn + tall));
            let at = |dr: f32, dt: f32, zz: f32| round(rc + dr, a + dt / (rc + dr), zz);
            let foot = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(x, y)| (x * deep, y * wide));
            let c = [
                at(foot[0].0, foot[0].1, z0),
                at(foot[1].0, foot[1].1, z0),
                at(foot[2].0, foot[2].1, z0),
                at(foot[3].0, foot[3].1, z0),
                at(foot[0].0, foot[0].1, z1),
                at(foot[1].0, foot[1].1, z1),
                at(foot[2].0, foot[2].1, z1),
                at(foot[3].0, foot[3].1, z1),
            ];
            b.style = 205 + (hash(seed, 6, 9) * 44.0) as u8;
            b.block(c, parts::FACADE, parts::ROOF, false);
        }
    }
    b.style = 255;
}

/// The bay in the far wall: a hall round the axis, ribs across it, light
/// panels along its ceiling, the control room's windows in its end wall
/// over the bay's number in stripes, berths along its sides; and the
/// gantry the service arms hang from.
fn bay(b: &mut Builder) {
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
        band(b, sides, &circle(r), za, &circle(r), zf, &inward, part::HULL);
        let inner = r - 16.0;
        band(b, sides, &circle(r), zf, &circle(inner), zf, &|_| -Vec3::Z, part::DARK);
        band(b, sides, &circle(inner), zf, &circle(inner), za + span, &inward, part::ACCENT);
        band(b, sides, &circle(inner), za + span, &circle(r), za + span, &|_| Vec3::Z, part::DARK);
    }
    // Light panels along the ceiling, and either side of it.
    for a in [PI / 2.0, PI / 2.0 - 0.55, PI / 2.0 + 0.55] {
        let half = 0.05;
        let rr = r - 1.0;
        b.flat(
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
    band(b, sides, &circle(r), z1, &circle(0.0), z1, &|_| -Vec3::Z, part::HULL);
    let w = 200.0;
    b.flat(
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
        b.flat(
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
    b.cuboid(Vec3::new(-80.0, -150.0, z1 - 12.0), Vec3::new(80.0, 70.0, z1 - 1.0), part::ACCENT);
    b.flat(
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
            b.flat(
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
    b.beam(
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
/// `interior.rs`'s).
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
fn head(b: &mut Builder, tool: u32) {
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

// ---------------------------------------------------------------------------
// The city.
// ---------------------------------------------------------------------------

/// A hash of a few numbers, 0..1.
pub(super) fn hash(a: u32, b: u32, c: u32) -> f32 {
    let mut h = a
        .wrapping_mul(0x9e37_79b9)
        .wrapping_add(b.wrapping_mul(0x85eb_ca6b))
        .wrapping_add(c.wrapping_mul(0xc2b2_ae35))
        ^ 0x27d4_eb2f;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    (h & 0xff_ffff) as f32 / 16_777_215.0
}

/// A point of the city: `s` metres round the wall from the band's middle
/// (which faces +x), `z` along, `h` up off the ground toward the axis.
fn city_at(s: f32, z: f32, h: f32) -> Vec3 {
    let a = s / HAB_RADIUS as f32;
    round(HAB_RADIUS as f32 - h, a, z)
}

/// A building's storey, from `h0` to `h1` up, over the footprint centred
/// at (`s`, `z`), `w` round and `d` along: a box with its walls standing
/// straight up from the curved ground.
fn storey(b: &mut Builder, s: f32, z: f32, w: f32, d: f32, h0: f32, h1: f32, wall: u8, roof: u8) {
    frustum(b, s, z, (w, d), (w, d), h0, h1, wall, roof);
}

/// A storey narrowing from `bottom` (round, along) to `top`: a tapering
/// shaft, or a crown.
#[allow(clippy::too_many_arguments)]
fn frustum(b: &mut Builder, s: f32, z: f32, bottom: (f32, f32), top: (f32, f32), h0: f32, h1: f32, wall: u8, roof: u8) {
    let at = |(w, d): (f32, f32), h: f32| {
        [(-w, -d), (w, -d), (w, d), (-w, d)].map(|(x, y)| city_at(s + x * 0.5, z + y * 0.5, h))
    };
    let (lo, hi) = (at(bottom, h0), at(top, h1));
    b.block([lo[0], lo[1], lo[2], lo[3], hi[0], hi[1], hi[2], hi[3]], wall, roof, false);
}

/// A round tower's storey: `sides` flat faces round (`s`, `z`), its
/// radius `r0` at the bottom, `r1` at the top.
#[allow(clippy::too_many_arguments)]
fn prism(b: &mut Builder, s: f32, z: f32, (r0, r1): (f32, f32), sides: usize, h0: f32, h1: f32, wall: u8, roof: u8) {
    let ring = |r: f32, h: f32| {
        (0..sides)
            .map(|k| {
                let a = TAU * (k as f32 + 0.5) / sides as f32;
                city_at(s + r * a.cos(), z + r * a.sin(), h)
            })
            .collect::<Vec<_>>()
    };
    let (lo, hi) = (ring(r0, h0), ring(r1, h1));
    let middle = city_at(s, z, (h0 + h1) * 0.5);
    for k in 0..sides {
        let j = (k + 1) % sides;
        let q = [lo[k], lo[j], hi[j], hi[k]];
        let out = (q[0] + q[1] + q[2] + q[3]) / 4.0 - middle;
        b.flat(q, out, wall);
    }
    let centre = city_at(s, z, h1);
    let up = centre - middle;
    for k in 0..sides {
        b.tri([centre, hi[k], hi[(k + 1) % sides]], up, roof);
    }
}

/// A band of city, variant `variant` (each lays its blocks out its own
/// way and has its tallest towers somewhere else along it), at level of
/// detail `lod` (1: a box a building, no storeys stepping in, nothing on
/// the roofs, low buildings left out). The band faces +x, runs `CITY_LENGTH`
/// from z 0, and ends either side in half a light trough.
fn city(b: &mut Builder, variant: u32, lod: u32) {
    let r = HAB_RADIUS as f32;
    let edge = r * PI / 3.0;
    let city_edge = edge - TROUGH;
    let length = CITY_LENGTH;
    // The ground: the curved wall, a column every 2 degrees.
    let columns = 58;
    let rows = 6;
    b.style = 0;
    for i in 0..columns {
        let s0 = -city_edge + 2.0 * city_edge * i as f32 / columns as f32;
        let s1 = -city_edge + 2.0 * city_edge * (i + 1) as f32 / columns as f32;
        for j in 0..rows {
            let z0 = length * j as f32 / rows as f32;
            let z1 = length * (j + 1) as f32 / rows as f32;
            let q = [city_at(s0, z0, 0.0), city_at(s1, z0, 0.0), city_at(s1, z1, 0.0), city_at(s0, z1, 0.0)];
            let n = q.map(|p| -Vec3::new(p.x, p.y, 0.0).normalize());
            b.quad(q, n, parts::GROUND);
        }
    }
    // Half a trough either side: its wall down, its floor of light.
    b.style = 255;
    for sense in [-1.0f32, 1.0] {
        let s_lip = sense * city_edge;
        let s_end = sense * edge;
        let wall = [
            city_at(s_lip, 0.0, 0.0),
            city_at(s_lip, length, 0.0),
            city_at(s_lip, length, -TROUGH_DEPTH),
            city_at(s_lip, 0.0, -TROUGH_DEPTH),
        ];
        let toward = city_at(s_end, length * 0.5, -TROUGH_DEPTH * 0.5) - city_at(s_lip, length * 0.5, -TROUGH_DEPTH * 0.5);
        b.flat(wall, toward, part::DARK);
        let steps = 3;
        for k in 0..steps {
            let a = s_lip + (s_end - s_lip) * k as f32 / steps as f32;
            let c = s_lip + (s_end - s_lip) * (k + 1) as f32 / steps as f32;
            let q = [
                city_at(a, 0.0, -TROUGH_DEPTH),
                city_at(c, 0.0, -TROUGH_DEPTH),
                city_at(c, length, -TROUGH_DEPTH),
                city_at(a, length, -TROUGH_DEPTH),
            ];
            let n = q.map(|p| -Vec3::new(p.x, p.y, 0.0).normalize());
            b.quad(q, n, parts::SUN);
        }
    }
    // The blocks.
    let across = ((2.0 * city_edge - 60.0) / BLOCK_ROUND).floor() as i32;
    let along = (length / BLOCK_ALONG).round() as i32;
    let first = -(across as f32) * BLOCK_ROUND * 0.5;
    // Where along this variant its tallest towers stand.
    let downtown = length * (0.2 + 0.6 * hash(variant, 7, 1));
    for i in 0..across {
        for j in 0..along {
            let s = first + (i as f32 + 0.5) * BLOCK_ROUND;
            let z = (j as f32 + 0.5) * BLOCK_ALONG;
            let seed = (variant * 1000 + i as u32) * 100 + j as u32;
            let w = BLOCK_ROUND - STREET_ROUND;
            let d = BLOCK_ALONG - STREET_ALONG;
            // How built up: highest toward the band's middle and its
            // downtown, with a district's own grain.
            let middle = (-(s / 950.0).powi(2)).exp();
            let core = (-((z - downtown) / 260.0).powi(2)).exp();
            let grain = hash(seed, 3, variant);
            let centre = middle * (0.35 + 0.65 * core);
            let height = 60.0 + 250.0 * (0.25 + 0.75 * centre) * (0.35 + 0.65 * grain);
            // Towers more often the nearer the middle and downtown.
            let tall = hash(seed, 19, variant) < 0.12 + 0.55 * centre;
            let kind = hash(seed, 11, variant);
            if kind < 0.06 {
                // A park, or a square: the ground marked, nothing built.
                if lod == 0 {
                    b.style = if kind < 0.04 { 201 } else { 202 };
                    let q = [
                        city_at(s - w * 0.5, z - d * 0.5, 0.3),
                        city_at(s + w * 0.5, z - d * 0.5, 0.3),
                        city_at(s + w * 0.5, z + d * 0.5, 0.3),
                        city_at(s - w * 0.5, z + d * 0.5, 0.3),
                    ];
                    let n = q.map(|p| -Vec3::new(p.x, p.y, 0.0).normalize());
                    b.quad(q, n, parts::GROUND);
                }
                continue;
            }
            if !tall {
                // Low blocks round a court.
                if lod == 1 {
                    b.style = (hash(seed, 5, 1) * 200.0) as u8;
                    storey(b, s, z, w, d, -3.0, 10.0 + 22.0 * hash(seed, 13, 2).powi(2), parts::FACADE, parts::ROOF);
                    continue;
                }
                // Round a court, buildings of their own height and build
                // (two along each long side); some blocks one hall instead.
                let h = 12.0 + 30.0 * hash(seed, 13, 2).powi(2);
                if hash(seed, 83, 18) < 0.15 {
                    b.style = (hash(seed, 17, 3) * 200.0) as u8;
                    storey(b, s, z, w - 6.0, d - 6.0, -3.0, h * 0.6, parts::FACADE, parts::ROOF);
                    continue;
                }
                let t = 16.0 + 10.0 * hash(seed, 89, 19);
                let (hw, hd) = (w * 0.5, (d - 2.0 * t) * 0.5);
                for (k, (cs, cz, cw, cd)) in [
                    (s - hw * 0.5, z - (d - t) * 0.5, hw, t),
                    (s + hw * 0.5, z - (d - t) * 0.5, hw, t),
                    (s - hw * 0.5, z + (d - t) * 0.5, hw, t),
                    (s + hw * 0.5, z + (d - t) * 0.5, hw, t),
                    (s - (w - t) * 0.5, z, t, 2.0 * hd),
                    (s + (w - t) * 0.5, z, t, 2.0 * hd),
                ]
                .into_iter()
                .enumerate()
                {
                    b.style = (hash(seed, 17 + k as u32, 3) * 200.0) as u8;
                    let hk = h * (0.5 + 0.9 * hash(seed, 23 + k as u32, 4));
                    storey(b, cs, cz, cw - 1.0, cd - 1.0, -3.0, hk, parts::FACADE, parts::ROOF);
                }
                continue;
            }
            // Towers: one to four lots.
            let lots: Vec<(f32, f32, f32, f32)> = if kind < 0.55 {
                let (hw, hd) = (w * 0.5, d * 0.5);
                vec![
                    (s - hw * 0.5, z - hd * 0.5, hw, hd),
                    (s + hw * 0.5, z - hd * 0.5, hw, hd),
                    (s - hw * 0.5, z + hd * 0.5, hw, hd),
                    (s + hw * 0.5, z + hd * 0.5, hw, hd),
                ]
            } else if kind < 0.8 {
                let hd = d * 0.5;
                vec![(s, z - hd * 0.5, w, hd), (s, z + hd * 0.5, w, hd)]
            } else {
                vec![(s, z, w, d)]
            };
            for (k, (ls, lz, lw, ld)) in lots.into_iter().enumerate() {
                let lot = seed * 7 + k as u32;
                b.style = (hash(lot, 29, 5) * 200.0) as u8;
                let h = height * (0.55 + 0.6 * hash(lot, 31, 6));
                let inset = 0.82 + 0.1 * hash(lot, 37, 7);
                let (fw, fd) = (lw * inset - 4.0, ld * inset - 4.0);
                if lod == 1 {
                    storey(b, ls, lz, fw, fd, -3.0, h, parts::FACADE, parts::ROOF);
                    continue;
                }
                // A podium, then the tower in one of its forms.
                let podium = 8.0 + 8.0 * hash(lot, 41, 8);
                storey(b, ls, lz, lw - 4.0, ld - 4.0, -3.0, podium, parts::FACADE, parts::ROOF);
                let form = hash(lot, 61, 13);
                let mut top_at = (ls, lz);
                let mut bottom = podium;
                let (mut sw, mut sd) = (fw * 0.85, fd * 0.85);
                if form < 0.36 {
                    // Up to three stages, each stepped in.
                    let stages = if h > 120.0 { 3 } else if h > 60.0 { 2 } else { 1 };
                    for stage in 0..stages {
                        let top = if stage + 1 == stages {
                            h
                        } else {
                            bottom + (h - bottom) * (0.5 + 0.2 * hash(lot, 43 + stage, 9))
                        };
                        storey(b, ls, lz, sw, sd, bottom, top, parts::FACADE, parts::ROOF);
                        bottom = top;
                        let step = 0.72 + 0.12 * hash(lot, 47 + stage, 10);
                        sw *= step;
                        sd *= step;
                    }
                } else if form < 0.56 {
                    // Round: eight or twelve faces, tapering a little, a
                    // narrower drum on top.
                    let sides = if hash(lot, 67, 14) < 0.6 { 8 } else { 10 };
                    let r = sw.min(sd) * 0.5;
                    let taper = 0.8 + 0.2 * hash(lot, 71, 15);
                    let drum = bottom + (h - bottom) * 0.88;
                    prism(b, ls, lz, (r, r * taper), sides, bottom, drum, parts::FACADE, parts::ROOF);
                    prism(b, ls, lz, (r * taper * 0.7, r * taper * 0.6), sides, drum, h, parts::FACADE, parts::ROOF);
                    bottom = h;
                    sw = r * taper;
                    sd = r * taper;
                } else if form < 0.72 {
                    // A slab: thin one way, its top sloping in.
                    let (tw, td) = if hash(lot, 73, 16) < 0.5 { (sw, sd * 0.42) } else { (sw * 0.42, sd) };
                    let shoulder = bottom + (h - bottom) * 0.9;
                    storey(b, ls, lz, tw, td, bottom, shoulder, parts::FACADE, parts::ROOF);
                    frustum(b, ls, lz, (tw, td), (tw * 0.6, td * 0.8), shoulder, h, parts::FACADE, parts::ROOF);
                    bottom = h;
                    sw = tw * 0.6;
                    sd = td * 0.8;
                } else if form < 0.88 {
                    // A shaft and a crown narrowing to a spire.
                    let crown = bottom + (h - bottom) * 0.82;
                    storey(b, ls, lz, sw, sd, bottom, crown, parts::FACADE, parts::ROOF);
                    frustum(b, ls, lz, (sw, sd), (sw * 0.45, sd * 0.45), crown, h, parts::FACADE, parts::ROOF);
                    frustum(b, ls, lz, (sw * 0.2, sd * 0.2), (0.6, 0.6), h, h + (h - crown) * 0.8, part::ACCENT, part::ACCENT);
                    bottom = h;
                    sw *= 0.45;
                    sd *= 0.45;
                } else {
                    // Twins, a bridge between them two thirds up.
                    let along_s = sw >= sd;
                    let (tw, td) = if along_s { (sw * 0.38, sd) } else { (sw, sd * 0.38) };
                    let off = if along_s { (sw * 0.31, 0.0) } else { (0.0, sd * 0.31) };
                    let h2 = h * (0.8 + 0.15 * hash(lot, 79, 17));
                    storey(b, ls - off.0, lz - off.1, tw, td, bottom, h, parts::FACADE, parts::ROOF);
                    storey(b, ls + off.0, lz + off.1, tw, td, bottom, h2, parts::FACADE, parts::ROOF);
                    let bridge = bottom + (h2 - bottom) * 0.66;
                    let (bw, bd) = if along_s { (sw * 0.3, td * 0.35) } else { (tw * 0.35, sd * 0.3) };
                    storey(b, ls, lz, bw, bd, bridge, bridge + 8.0, parts::FACADE, parts::ROOF);
                    bottom = h;
                    sw = tw;
                    sd = td;
                    // The roof plant and mast on the taller of the two.
                    top_at = (ls - off.0, lz - off.1);
                }
                // On the roof: plant, and on the tall ones a mast with its
                // light.
                if (0.72..0.88).contains(&form) || h < 60.0 {
                    continue;
                }
                let (ls, lz) = top_at;
                let plant = 4.0 + 4.0 * hash(lot, 53, 11);
                b.style = 255;
                storey(b, ls, lz, sw * 0.6, sd * 0.5, bottom, bottom + plant, part::DARK, part::DARK);
                if h > 110.0 {
                    let mast = 12.0 + 25.0 * hash(lot, 59, 12);
                    storey(b, ls, lz, 1.4, 1.4, bottom + plant, bottom + plant + mast, part::DARK, part::DARK);
                    storey(b, ls, lz, 2.4, 2.4, bottom + plant + mast, bottom + plant + mast + 2.4, parts::BEACON, parts::BEACON);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_piece_is_sound_and_light_on_triangles() {
        for p in 0..piece::COUNT {
            let m = mesh(p);
            let triangles = m.indices.len() / 3;
            assert!(triangles > 0, "piece {p}");
            let limit = if p >= piece::CITY { 16_000 } else { 9000 };
            assert!(triangles < limit, "piece {p}: {triangles} triangles");
            assert!(m.indices.iter().all(|&i| (i as usize) < m.vertices.len()));
        }
        // The far level of detail is far lighter.
        for v in 0..CITY_VARIANTS {
            let near = mesh(piece::CITY + 2 * v).indices.len();
            let far = mesh(piece::CITY + 2 * v + 1).indices.len();
            assert!(far * 2 < near, "variant {v}: {far} against {near}");
        }
    }

    #[test]
    fn every_face_is_wound_toward_its_normal() {
        for p in 0..piece::COUNT {
            let m = mesh(p);
            for t in m.indices.chunks(3) {
                let [a, b, c] =
                    [0, 1, 2].map(|k| Vec3::from(m.vertices[t[k] as usize].position));
                let n = Vec3::from(m.vertices[t[0] as usize].normal);
                let face = (b - a).cross(c - a);
                // Slivers (a sphere's poles) say nothing of their side.
                let e = (b - a).length().max((c - a).length());
                if face.length() < 1e-4 * e * e.max(1.0) {
                    continue;
                }
                assert!(face.dot(n) >= -1e-3 * face.length(), "piece {p}: {a} {b} {c} {n}");
            }
        }
    }

    #[test]
    fn the_city_stays_inside_the_habitat() {
        for p in piece::CITY..piece::STATION {
            for v in mesh(p).vertices {
                let q = Vec3::from(v.position);
                let r = q.x.hypot(q.y);
                assert!(r <= HAB_RADIUS as f32 + TROUGH_DEPTH + 1.0, "{q}");
                // Nothing reaches up near the way through the middle.
                assert!(r > HAB_RADIUS as f32 - 480.0, "{q}");
                assert!((-1.0..=CITY_LENGTH + 1.0).contains(&q.z), "{q}");
            }
        }
    }
}
