//! The starbase's pieces as meshes (`models::Key::Base`), built from flat
//! quads and smooth tubes rather than distance fields, in the base's own
//! frame: the megastructure and its entrance outside, the airlock below
//! them, the habitat's end walls and the bands of its city, and the bay.
//!
//! Every surface faces the way it is seen from, wound counter-clockwise
//! from that side, as every model is (`fs_model` culls the other). Sizes
//! are metres and the placing's scale 1; the city's bands are turned about
//! the axis and moved along it.
//!
//! A vertex carries its part (`models::part`, and `parts` here) and a tone
//! 0..255 the part's shading reads its own way (`base_structure`): which
//! tower a facade belongs to, how a building is built, a beacon.

use glam::Vec3;
use std::f32::consts::{PI, TAU};

use super::super::models::{Mesh, ShipVertex, part};

mod airlock;
pub mod bay;
mod entrance;
pub mod habitat;
mod megastructure;
pub mod orbit;

/// The starbase's pieces (`Key::Base { piece }`).
pub mod piece {
    /// The entrance: the stepped pit down from the mouth, its apron and
    /// the pylons round it.
    pub const ENTRANCE: u32 = 0;
    /// The megastructure the mouth is in: its rim, underside and stem,
    /// and what stands on its dish.
    pub const STRUCTURE: u32 = 1;
    /// The megastructure's dish, its upper face.
    pub const PLATING: u32 = 2;
    /// The airlock, and a leaf each of its outer and inner doors.
    pub const AIRLOCK: u32 = 3;
    pub const OUTER_LEAF: u32 = 4;
    pub const INNER_LEAF: u32 = 5;
    /// The bay in the habitat's far end; its service arms' links and
    /// joints, and their tools.
    pub const BAY: u32 = 6;
    pub const UPPER: u32 = 7;
    pub const LOWER: u32 = 8;
    pub const JOINT: u32 = 9;
    pub const WELDER: u32 = 10;
    pub const COUPLER: u32 = 11;
    pub const SCANNER: u32 = 12;
    /// The habitat's end walls, round the airlock and round the bay: each
    /// for close by, and after it the same for far off (`distant`).
    pub const NEAR_WALL: u32 = 13;
    pub const FAR_WALL: u32 = 15;
    /// The city's bands: `CITY + variant * 2 + lod`.
    pub const CITY: u32 = 17;
    /// In orbit round the world (`mesh::orbit`): a ring station, a spire
    /// station, a railgun platform and a sensor satellite.
    pub const ORBIT_STATION: u32 = CITY + 2 * super::habitat::CITY_VARIANTS;
    pub const ORBIT_SPIRE: u32 = ORBIT_STATION + 1;
    pub const ORBIT_PLATFORM: u32 = ORBIT_STATION + 2;
    pub const ORBIT_ARRAY: u32 = ORBIT_STATION + 3;
    pub const COUNT: u32 = ORBIT_STATION + 4;
}

/// Whether `piece` orbits the world, shaded apart from the rest
/// (`models::BASE_ORBIT`).
pub fn orbiting(piece: u32) -> bool {
    (piece::ORBIT_STATION..=piece::ORBIT_ARRAY).contains(&piece)
}

/// Whether `piece` is the megastructure or its entrance, shaded apart from
/// the rest (`models::BASE_SURFACE`).
pub fn outside(piece: u32) -> bool {
    piece == piece::STRUCTURE || piece == piece::ENTRANCE
}

/// Whether `piece` is the habitat's, its city or its end walls, shaded apart
/// from the rest (`models::BASE_HABITAT`).
pub fn habitat(piece: u32) -> bool {
    (piece::NEAR_WALL..piece::ORBIT_STATION).contains(&piece)
}

/// Whether `piece` is one of the habitat's for far off
/// (`models::BASE_DISTANT`): the second of each pair.
pub fn distant(piece: u32) -> bool {
    habitat(piece) && (piece - piece::NEAR_WALL) % 2 == 1
}

/// Parts of the starbase's own, after `models::part`'s.
pub mod parts {
    /// A lamp, lit by itself.
    pub const LIGHT: u8 = 11;
    /// Yellow and black stripes.
    pub const HAZARD: u8 = 12;
    /// A block's or a tower's face: windows floor by floor, by its tone.
    pub const TOWER: u8 = 13;
    /// The megastructure's dish (`fs_plating`).
    pub const GROUND: u8 = 14;
    /// The beacons on the entrance's pylons.
    pub const NEON: u8 = 15;
    /// The habitat's (`habitat.wesl`): a building's walls and windows, its
    /// build by its tone; a roof; the city's ground; a light trough; a red
    /// light on a mast.
    pub const FACADE: u8 = 16;
    pub const ROOF: u8 = 17;
    pub const STREET: u8 = 18;
    pub const SUN: u8 = 19;
    pub const BEACON: u8 = 20;
}

/// A neon's tone: what it does.
pub mod neon {
    /// Red, blinking.
    pub const BEACON: u8 = 249;
}

pub(super) struct Builder {
    vertices: Vec<ShipVertex>,
    indices: Vec<u32>,
    /// The tone of the vertices added from here on.
    pub tone: u8,
}

impl Builder {
    fn new() -> Self {
        Builder {
            vertices: Vec::new(),
            indices: Vec::new(),
            tone: 255,
        }
    }

    fn vertex(&mut self, p: Vec3, n: Vec3, part: u8) -> u32 {
        self.vertices.push(ShipVertex {
            position: p.to_array(),
            normal: n.normalize_or(Vec3::Z).to_array(),
            extra: [self.tone, part, 0, 255],
        });
        self.vertices.len() as u32 - 1
    }

    /// A quad through `q` in order round it, seen from the side its
    /// corners' normals `n` point to.
    pub fn quad(&mut self, q: [Vec3; 4], n: [Vec3; 4], part: u8) {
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

    pub fn flat(&mut self, q: [Vec3; 4], n: Vec3, part: u8) {
        self.quad(q, [n; 4], part);
    }

    /// A box from `lo` to `hi`, seen from outside.
    pub fn cuboid(&mut self, lo: Vec3, hi: Vec3, part: u8) {
        self.faces(lo, hi, [Some(part); 6]);
    }

    /// A box from `lo` to `hi`, a part a face (+x, -x, +y, -y, +z, -z),
    /// those with none left open.
    pub fn faces(&mut self, lo: Vec3, hi: Vec3, parts: [Option<u8>; 6]) {
        let centre = (lo + hi) * 0.5;
        let half = (hi - lo) * 0.5;
        let axes = [Vec3::X, Vec3::Y, Vec3::Z];
        for (face, part) in parts.into_iter().enumerate() {
            let Some(part) = part else { continue };
            let axis = face / 2;
            let n = axes[axis] * if face % 2 == 0 { 1.0 } else { -1.0 };
            let (u, v) = (axes[(axis + 1) % 3], axes[(axis + 2) % 3]);
            let c = centre + n * half.dot(axes[axis]);
            let (hu, hv) = (u * half.dot(u), v * half.dot(v));
            self.flat(
                [c - hu - hv, c + hu - hv, c + hu + hv, c - hu + hv],
                n,
                part,
            );
        }
    }

    /// A block standing on the plane `z = from` and rising to `to` (toward
    /// -z, out of the base's surface): `half` across along `u` and along
    /// the way square to it, about `centre`. Its sides and its roof.
    pub fn block(
        &mut self,
        centre: Vec3,
        u: Vec3,
        half: [f32; 2],
        span: [f32; 2],
        side: u8,
        roof: u8,
    ) {
        let v = Vec3::Z.cross(u);
        let (a, b) = (u * half[0], v * half[1]);
        let at = |x: f32, y: f32, z: f32| Vec3::new(centre.x, centre.y, z) + a * x + b * y;
        let [from, to] = span;
        for (x0, y0, x1, y1, n) in [
            (1.0, -1.0, 1.0, 1.0, u),
            (-1.0, 1.0, -1.0, -1.0, -u),
            (1.0, 1.0, -1.0, 1.0, v),
            (-1.0, -1.0, 1.0, -1.0, -v),
        ] {
            self.flat(
                [
                    at(x0, y0, from),
                    at(x1, y1, from),
                    at(x1, y1, to),
                    at(x0, y0, to),
                ],
                n,
                side,
            );
        }
        self.flat(
            [
                at(-1.0, -1.0, to),
                at(1.0, -1.0, to),
                at(1.0, 1.0, to),
                at(-1.0, 1.0, to),
            ],
            -Vec3::Z,
            roof,
        );
    }

    /// A triangle seen from the side `n` points to.
    pub fn tri(&mut self, t: [Vec3; 3], n: Vec3, part: u8) {
        let v = t.map(|p| self.vertex(p, n, part));
        if (t[1] - t[0]).cross(t[2] - t[0]).dot(n) >= 0.0 {
            self.indices.extend(v);
        } else {
            self.indices.extend([v[0], v[2], v[1]]);
        }
    }

    /// A tube from `a` to `b` of radius `r` in `sides`, its sides smooth,
    /// and its ends capped if `caps`.
    pub fn tube(&mut self, a: Vec3, b: Vec3, r: f32, sides: usize, part: u8, caps: bool) {
        let axis = (b - a).normalize_or(Vec3::Y);
        let u = axis.any_orthonormal_vector();
        let v = axis.cross(u);
        let round = |k: usize| {
            let t = TAU * k as f32 / sides as f32;
            u * t.cos() + v * t.sin()
        };
        for k in 0..sides {
            let (d0, d1) = (round(k), round(k + 1));
            self.quad(
                [a + d0 * r, a + d1 * r, b + d1 * r, b + d0 * r],
                [d0, d1, d1, d0],
                part,
            );
            if caps {
                self.tri([a, a + d1 * r, a + d0 * r], -axis, part);
                self.tri([b, b + d0 * r, b + d1 * r], axis, part);
            }
        }
    }

    /// A sphere of radius `r` about `c`, in rings.
    pub fn sphere(&mut self, c: Vec3, r: f32, part: u8) {
        let (rings, sides) = (8, 12);
        let at = |i: usize, k: usize| {
            let lat = PI * (i as f32 / rings as f32 - 0.5);
            let lon = TAU * k as f32 / sides as f32;
            Vec3::new(lat.cos() * lon.cos(), lat.sin(), lat.cos() * lon.sin())
        };
        for i in 0..rings {
            for k in 0..sides {
                let q = [at(i, k), at(i, k + 1), at(i + 1, k + 1), at(i + 1, k)];
                if i == 0 || i == rings - 1 {
                    // The poles: one corner shared, so a fan of triangles.
                    let t = if i == 0 {
                        [q[0], q[2], q[3]]
                    } else {
                        [q[0], q[1], q[2]]
                    };
                    let n = (t[0] + t[1] + t[2]).normalize();
                    self.tri(t.map(|d| c + d * r), n, part);
                } else {
                    self.quad(q.map(|d| c + d * r), q, part);
                }
            }
        }
    }

    /// A flat quad seen from the side `toward` points to.
    pub fn facing(&mut self, q: [Vec3; 4], toward: Vec3, part: u8) {
        let mut n = (q[1] - q[0]).cross(q[2] - q[0]) + (q[2] - q[0]).cross(q[3] - q[0]);
        if n.dot(toward) < 0.0 {
            n = -n;
        }
        self.quad(q, [n.normalize_or(toward); 4], part);
    }

    /// A box with corners `c` (the four of its bottom, then the four of its
    /// top above them, in order round it): its sides and top, seen from
    /// outside; its bottom too if `bottom`.
    pub fn hexa(&mut self, c: [Vec3; 8], wall: u8, top: u8, bottom: bool) {
        let middle = c.iter().copied().sum::<Vec3>() / 8.0;
        for k in 0..4 {
            let j = (k + 1) % 4;
            let q = [c[k], c[j], c[j + 4], c[k + 4]];
            let out = (q[0] + q[1] + q[2] + q[3]) / 4.0 - middle;
            self.facing(q, out, wall);
        }
        let up = (c[4] + c[5] + c[6] + c[7]) / 4.0 - middle;
        self.facing([c[4], c[5], c[6], c[7]], up, top);
        if bottom {
            self.facing([c[0], c[1], c[2], c[3]], -up, wall);
        }
    }

    /// A girder of `w` by `h` from `a` to `b`, `up` its height's way; the
    /// face toward `up` in part `top`; its ends closed.
    #[allow(clippy::too_many_arguments)]
    pub fn girder(&mut self, a: Vec3, b: Vec3, w: f32, h: f32, up: Vec3, side: u8, top: u8) {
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
            self.facing(q, out, part);
        }
        self.facing([c[0], c[1], c[2], c[3]], -along, side);
        self.facing([c[4], c[5], c[6], c[7]], along, side);
    }

    fn mesh(self) -> Mesh {
        Mesh {
            vertices: self.vertices,
            indices: self.indices,
        }
    }
}

/// Round the way in's axis: the point at radius `r`, angle `a`, depth `z`.
pub(super) fn round(r: f32, a: f32, z: f32) -> Vec3 {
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
#[allow(clippy::too_many_arguments)]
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
        let (a0, a1) = (
            TAU * k as f32 / sides as f32,
            TAU * (k + 1) as f32 / sides as f32,
        );
        let q = [
            round(r0(a0), a0, z0),
            round(r0(a1), a1, z0),
            round(r1(a1), a1, z1),
            round(r1(a0), a0, z1),
        ];
        b.facing(q, toward((a0 + a1) * 0.5), part);
    }
}

/// The mesh of piece `piece` (`piece::*`).
pub fn build(piece: u32) -> Mesh {
    let mut b = Builder::new();
    match piece {
        piece::ENTRANCE => entrance::entrance(&mut b),
        piece::STRUCTURE => megastructure::structure(&mut b),
        piece::PLATING => megastructure::plating(&mut b),
        piece::AIRLOCK => airlock::airlock(&mut b),
        piece::OUTER_LEAF => airlock::outer_leaf(&mut b),
        piece::INNER_LEAF => airlock::inner_leaf(&mut b),
        piece::BAY => bay::bay(&mut b),
        piece::UPPER => b.tube(Vec3::ZERO, Vec3::Z * bay::UPPER, 1.5, 16, part::HULL, false),
        piece::LOWER => b.tube(Vec3::ZERO, Vec3::Z * bay::LOWER, 1.2, 16, part::HULL, false),
        piece::JOINT => b.sphere(Vec3::ZERO, 2.2, part::ACCENT),
        piece::WELDER | piece::COUPLER | piece::SCANNER => bay::head(&mut b, piece - piece::WELDER),
        p if (piece::NEAR_WALL..piece::CITY).contains(&p) => {
            habitat::end_wall(&mut b, p >= piece::FAR_WALL)
        }
        piece::ORBIT_STATION => orbit::station(&mut b),
        piece::ORBIT_SPIRE => orbit::spire(&mut b),
        piece::ORBIT_PLATFORM => orbit::platform(&mut b),
        piece::ORBIT_ARRAY => orbit::array(&mut b),
        p => {
            let k = p - piece::CITY;
            habitat::city(&mut b, k / 2, k % 2);
        }
    }
    b.mesh()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_piece_is_light_on_triangles_and_faces_where_it_says() {
        for p in 0..piece::COUNT {
            let m = build(p);
            let triangles = m.indices.len() / 3;
            assert!(triangles > 0, "piece {p}");
            let most = if habitat(p) { 16_000 } else { 9000 };
            assert!(triangles < most, "piece {p}: {triangles} triangles");
            assert!(m.indices.iter().all(|&i| (i as usize) < m.vertices.len()));
            // Wound counter-clockwise seen from the side it faces.
            for t in m.indices.chunks(3) {
                let [a, b, c] = [0, 1, 2].map(|k| Vec3::from(m.vertices[t[k] as usize].position));
                let n = Vec3::from(m.vertices[t[0] as usize].normal);
                let face = (b - a).cross(c - a);
                // Slivers (a sphere's poles) say nothing of their side.
                let e = (b - a).length().max((c - a).length());
                if face.length() < 1e-4 * e * e.max(1.0) {
                    continue;
                }
                assert!(
                    face.dot(n) >= -1e-3 * face.length(),
                    "piece {p}: {a} {b} {c} {n}"
                );
            }
        }
    }
}
