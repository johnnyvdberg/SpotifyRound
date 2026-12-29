//! The models of the 3D dive, generated when the scene is built.
//!
//! Nothing is loaded from disk: every model comes from a handful of generators —
//! surfaces of revolution, lofted bodies, extrusions and ribbons — so a fish, a
//! fluted column or a galleon's hull is a few dozen lines of numbers. Each
//! vertex carries a colour multiplier, for the countershading of a fish or the
//! planks of a hull, and two animation coordinates the vertex shader bends by:
//! `aux.x` runs along a body from tail (-1) to head (+1), or along an arm from
//! root (0) to tip (1); `aux.y` runs up a plant from root (0) to tip (1). A
//! ray's or a turtle's wings beat as a whale's flukes do, so for them `aux.x`
//! runs from the body (+1) out to the tip of a wing or flipper (-1).
//!
//! Each model is also built coarser, at up to [`LODS`] levels of detail, from
//! the same recipe with half the segments at each step: [`Lod`] records how
//! far each strays from the full model, so the renderer only draws it where
//! the difference is too small to see. `glam` does the vector math and
//! meshoptimizer reorders the finished vertices and triangles for the GPU's
//! fetch and post-transform caches.

use std::cell::Cell;
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

use glam::Vec3;

// The museum's models are built only to bake them (`baked`).
#[cfg(test)]
mod exhibits;

/// Levels of detail per model, the full one first.
pub const LODS: usize = 3;

thread_local! {
    /// How many times coarser than its full detail a model is being built.
    static COARSER: Cell<u32> = const { Cell::new(0) };
    /// How far the last coarser level of a scan strays from its full
    /// detail, in the model's own units: the simplifier's own reckoning,
    /// which a streamed model's levels are measured by (`streamed`).
    static CAST_ERROR: Cell<f32> = const { Cell::new(0.0) };
}

/// `n` segments, halved for each step coarser, but never fewer than `least`.
fn fewer(n: usize, least: usize) -> usize {
    (n >> COARSER.get()).max(least.min(n))
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub colour: [f32; 3],
    pub aux: [f32; 2],
}

/// The GPU's vertex record: f32 positions (geometry and the tunnel need
/// them), snorm8 normals, unorm8 colour, f16 aux (it feeds animate(), so
/// 1/255 steps would show on a fish's body). 24 B instead of 44.
///
/// A model's colour multiplies its instance's, and is often more than 1: a
/// dark whale's pale callosities, a penguin's white front, a fish's bright
/// belly. The colour's fourth byte carries that gain ([`GAIN`]), so the
/// three keep their full 8 bits under it and a colour of 1 or less is
/// stored exactly as it was (the byte 255, as before there was a gain);
/// `vs_model` multiplies it back.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Packed {
    pub pos: [f32; 3],
    pub normal: [i8; 4],
    pub colour: [u8; 4],
    pub aux: [u16; 2],
}

/// The brightest a model's colour can be, as a multiple of its instance's
/// ([`Packed`]); `vs_model`'s `MODEL_GAIN` is the same.
pub const GAIN: f32 = 8.0;

impl From<&Vertex> for Packed {
    fn from(v: &Vertex) -> Self {
        Self {
            pos: v.pos,
            normal: [
                (v.normal[0].clamp(-1.0, 1.0) * 127.0).round() as i8,
                (v.normal[1].clamp(-1.0, 1.0) * 127.0).round() as i8,
                (v.normal[2].clamp(-1.0, 1.0) * 127.0).round() as i8,
                0,
            ],
            colour: {
                // The gain's own steps, so the colour is divided by exactly
                // what the shader multiplies it by.
                let most = v.colour.iter().fold(1.0f32, |m, &c| m.max(c)).min(GAIN);
                let step = ((most - 1.0) / (GAIN - 1.0) * 255.0).ceil();
                let gain = 1.0 + step / 255.0 * (GAIN - 1.0);
                let byte = |c: f32| ((c / gain).clamp(0.0, 1.0) * 255.0).round() as u8;
                [
                    byte(v.colour[0]),
                    byte(v.colour[1]),
                    byte(v.colour[2]),
                    // 255 for no gain, as every vertex was before it, so
                    // the baked models' bytes stand.
                    255 - step as u8,
                ]
            },
            aux: [
                half::f16::from_f32(v.aux[0]).to_bits(),
                half::f16::from_f32(v.aux[1]).to_bits(),
            ],
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl Mesh {
    /// Its box, `[lowest, highest]` corner; -1 to 1 for an empty mesh.
    fn bounds(&self) -> [[f32; 3]; 2] {
        if self.vertices.is_empty() {
            return UNIT_BOX;
        }
        self.vertices
            .iter()
            .fold([[f32::MAX; 3], [f32::MIN; 3]], |[lo, hi], v| {
                [
                    [0, 1, 2].map(|k| lo[k].min(v.pos[k])),
                    [0, 1, 2].map(|k| hi[k].max(v.pos[k])),
                ]
            })
    }
}

/// The nearest point of triangle `t` to `p`, as barycentric weights of its
/// corners.
fn closest_on_triangle(p: [f32; 3], t: [[f32; 3]; 3]) -> [f32; 3] {
    let p = Vec3::from_array(p);
    let [a, b, c] = t.map(Vec3::from_array);
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return [1.0, 0.0, 0.0];
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return [0.0, 1.0, 0.0];
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return [1.0 - v, v, 0.0];
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return [0.0, 0.0, 1.0];
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return [1.0 - w, 0.0, w];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return [0.0, 1.0 - w, w];
    }
    let denom = 1.0 / (va + vb + vc);
    let (v, w) = (vb * denom, vc * denom);
    [1.0 - v - w, v, w]
}

fn jitter(i: u32, salt: u32) -> f32 {
    let mut h = i.wrapping_mul(0x9e37_79b9) ^ salt.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    (h & 0xffff) as f32 / 65535.0
}

impl Mesh {
    fn vertex(&mut self, pos: [f32; 3], colour: [f32; 3], aux: [f32; 2]) -> u32 {
        self.vertices.push(Vertex {
            pos,
            normal: [0.0; 3],
            colour,
            aux,
        });
        self.vertices.len() as u32 - 1
    }

    fn tri(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend_from_slice(&[a, b, c]);
    }

    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.tri(a, b, c);
        self.tri(a, c, d);
    }

    /// Smooth normals from the faces around each vertex.
    fn smooth(mut self) -> Self {
        let mut normals = vec![Vec3::ZERO; self.vertices.len()];
        for t in self.indices.as_chunks::<3>().0 {
            let [a, b, c] = [t[0] as usize, t[1] as usize, t[2] as usize];
            let n = (Vec3::from_array(self.vertices[b].pos)
                - Vec3::from_array(self.vertices[a].pos))
            .cross(Vec3::from_array(self.vertices[c].pos) - Vec3::from_array(self.vertices[a].pos));
            for i in [a, b, c] {
                normals[i] += n;
            }
        }
        for (v, n) in self.vertices.iter_mut().zip(normals) {
            v.normal = n.normalize_or_zero().to_array();
        }
        self
    }

    /// Normals smoothed only between faces less than `angle` radians apart:
    /// each corner takes the faces round its vertex that lie near its own
    /// face's plane, and a vertex splits where an edge is sharper.
    fn creased(self, angle: f32) -> Self {
        let limit = angle.cos();
        let p = |i: u32| Vec3::from_array(self.vertices[i as usize].pos);
        let tris = self.indices.as_chunks::<3>().0;
        // Area-weighted face normals, and the faces round each vertex.
        let face: Vec<Vec3> = tris
            .iter()
            .map(|t| (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0])))
            .collect();
        let mut round = vec![vec![]; self.vertices.len()];
        for (f, t) in tris.iter().enumerate() {
            for &i in t {
                round[i as usize].push(f);
            }
        }
        let mut out = Mesh::default();
        let mut made: HashMap<(u32, [u32; 3]), u32> = HashMap::new();
        for (f, t) in tris.iter().enumerate() {
            let own = face[f].normalize_or_zero();
            for &i in t {
                let n = round[i as usize]
                    .iter()
                    .filter(|&&g| face[g].normalize_or_zero().dot(own) >= limit)
                    .map(|&g| face[g])
                    .sum::<Vec3>()
                    .normalize_or_zero();
                let key = (i, n.to_array().map(|c| (c * 64.0).round() as i32 as u32));
                let j = *made.entry(key).or_insert_with(|| {
                    let v = self.vertices[i as usize];
                    out.vertices.push(Vertex {
                        normal: n.to_array(),
                        ..v
                    });
                    out.vertices.len() as u32 - 1
                });
                out.indices.push(j);
            }
        }
        out
    }

    /// A triangle with its own vertices and a flat normal, for hard edges.
    fn flat(&mut self, p: [[f32; 3]; 3], colour: [f32; 3], aux: impl Fn([f32; 3]) -> [f32; 2]) {
        let n = (Vec3::from_array(p[1]) - Vec3::from_array(p[0]))
            .cross(Vec3::from_array(p[2]) - Vec3::from_array(p[0]))
            .normalize_or_zero()
            .to_array();
        let base = self.vertices.len() as u32;
        for q in p {
            self.vertices.push(Vertex {
                pos: q,
                normal: n,
                colour,
                aux: aux(q),
            });
        }
        self.tri(base, base + 1, base + 2);
    }

    /// A quad with its own vertices and one flat normal across both
    /// triangles: a facet, with a colour at each corner.
    fn facet(&mut self, p: [[f32; 3]; 4], colour: [[f32; 3]; 4], aux: [f32; 2]) {
        let n = (Vec3::from_array(p[2]) - Vec3::from_array(p[0]))
            .cross(Vec3::from_array(p[3]) - Vec3::from_array(p[1]))
            .normalize_or_zero()
            .to_array();
        let base = self.vertices.len() as u32;
        for (pos, colour) in p.into_iter().zip(colour) {
            self.vertices.push(Vertex {
                pos,
                normal: n,
                colour,
                aux,
            });
        }
        self.quad(base, base + 1, base + 2, base + 3);
    }

    /// A triangle with its own vertices, one flat normal and a colour at
    /// each corner.
    fn facet_tri(&mut self, p: [[f32; 3]; 3], colour: [[f32; 3]; 3], aux: [f32; 2]) {
        let n = (Vec3::from_array(p[1]) - Vec3::from_array(p[0]))
            .cross(Vec3::from_array(p[2]) - Vec3::from_array(p[0]))
            .normalize_or_zero()
            .to_array();
        let base = self.vertices.len() as u32;
        for (pos, colour) in p.into_iter().zip(colour) {
            self.vertices.push(Vertex {
                pos,
                normal: n,
                colour,
                aux,
            });
        }
        self.tri(base, base + 1, base + 2);
    }

    pub fn append(&mut self, other: Mesh) {
        let base = self.vertices.len() as u32;
        self.vertices.extend(other.vertices);
        self.indices.extend(other.indices.iter().map(|i| i + base));
    }

    /// Move every vertex with `f`, rotating normals with `g`.
    fn map(mut self, f: impl Fn([f32; 3]) -> [f32; 3], g: impl Fn([f32; 3]) -> [f32; 3]) -> Self {
        for v in &mut self.vertices {
            v.pos = f(v.pos);
            v.normal = Vec3::from_array(g(v.normal)).normalize_or_zero().to_array();
        }
        self
    }

    fn scaled(self, s: [f32; 3]) -> Self {
        self.map(
            move |p| [p[0] * s[0], p[1] * s[1], p[2] * s[2]],
            move |n| [n[0] / s[0], n[1] / s[1], n[2] / s[2]],
        )
    }

    /// Turn a shape built in the xy plane over onto its back, into xz.
    fn laid_flat(self) -> Self {
        self.map(|p| [p[0], p[2], -p[1]], |n| [n[0], n[2], -n[1]])
    }

    fn with_aux(mut self, f: impl Fn([f32; 3]) -> [f32; 2]) -> Self {
        for v in &mut self.vertices {
            v.aux = f(v.pos);
        }
        self
    }
}

/// A surface of revolution about y. `profile` is (radius, height) from bottom
/// to top; a zero radius closes the shape at that end. `radius` lets the
/// radius vary around the axis, for flutes.
fn lathe(
    profile: &[(f32, f32)],
    segments: usize,
    radius: impl Fn(f32, f32) -> f32,
    colour: impl Fn(f32, f32) -> [f32; 3],
    aux: impl Fn(f32) -> [f32; 2],
) -> Mesh {
    lathe_down_to(profile, segments, 5, radius, colour, aux)
}

/// [`lathe`], coarsening to as few as `least` segments: for thin parts, which
/// still read as round from a little way off with three sides.
fn lathe_down_to(
    profile: &[(f32, f32)],
    segments: usize,
    least: usize,
    radius: impl Fn(f32, f32) -> f32,
    colour: impl Fn(f32, f32) -> [f32; 3],
    aux: impl Fn(f32) -> [f32; 2],
) -> Mesh {
    let segments = fewer(segments, least);
    let mut m = Mesh::default();
    let mut rings = Vec::with_capacity(profile.len());
    for &(r, y) in profile {
        let ring: Vec<u32> = (0..segments)
            .map(|s| {
                let a = s as f32 / segments as f32 * TAU;
                let rr = r * radius(y, a);
                m.vertex([rr * a.cos(), y, rr * a.sin()], colour(y, a), aux(y))
            })
            .collect();
        rings.push(ring);
    }
    for w in rings.windows(2) {
        for s in 0..segments {
            let t = (s + 1) % segments;
            m.quad(w[0][s], w[1][s], w[1][t], w[0][t]);
        }
    }
    m.smooth()
}

/// A body lofted along x from `x0` (tail) to `x1` (head). At each station the
/// cross-section is an ellipse with separate upper and lower half-heights:
/// `section(x)` gives (centre height, top, bottom, half width).
fn loft(
    x0: f32,
    x1: f32,
    stations: usize,
    ring: usize,
    section: impl Fn(f32) -> (f32, f32, f32, f32),
    colour: impl Fn(f32, f32) -> [f32; 3],
) -> Mesh {
    let (stations, ring) = (fewer(stations, 4), fewer(ring, 4));
    let mut m = Mesh::default();
    let span = x1 - x0;
    let along = |x: f32| [((x - x0) / span) * 2.0 - 1.0, 0.0];
    let tail = m.vertex([x0, section(x0).0, 0.0], colour(x0, 0.0), along(x0));
    let mut rings = Vec::new();
    for i in 1..stations {
        let x = x0 + span * i as f32 / stations as f32;
        let (cy, top, bottom, hw) = section(x);
        let r: Vec<u32> = (0..ring)
            .map(|s| {
                let a = s as f32 / ring as f32 * TAU;
                let up = a.sin();
                let y = cy + up * if up > 0.0 { top } else { bottom };
                m.vertex([x, y, hw * a.cos()], colour(x, up), along(x))
            })
            .collect();
        rings.push(r);
    }
    let head = m.vertex([x1, section(x1).0, 0.0], colour(x1, 0.0), along(x1));
    // Wound so the normals `smooth` works out face out of the body: the
    // vertex lighting takes them as they are.
    for s in 0..ring {
        let t = (s + 1) % ring;
        m.tri(tail, rings[0][s], rings[0][t]);
        m.tri(head, rings[rings.len() - 1][t], rings[rings.len() - 1][s]);
    }
    for w in rings.windows(2) {
        for s in 0..ring {
            let t = (s + 1) % ring;
            m.quad(w[0][s], w[1][s], w[1][t], w[0][t]);
        }
    }
    m.smooth()
}

/// A flat polygon in the xy plane, `thickness` deep in z, with hard edges. The
/// polygon must be star-shaped about its first point's centroid.
fn extrude(poly: &[[f32; 2]], thickness: f32, colour: [f32; 3]) -> Mesh {
    let mut m = Mesh::default();
    let n = poly.len();
    let c = poly.iter().fold([0.0, 0.0], |a, p| {
        [a[0] + p[0] / n as f32, a[1] + p[1] / n as f32]
    });
    let h = thickness * 0.5;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        // Front and back caps, fanned from the centroid.
        m.flat(
            [[c[0], c[1], -h], [a[0], a[1], -h], [b[0], b[1], -h]],
            colour,
            |_| [0.0; 2],
        );
        m.flat(
            [[c[0], c[1], h], [b[0], b[1], h], [a[0], a[1], h]],
            colour,
            |_| [0.0; 2],
        );
        // The side.
        m.flat(
            [[a[0], a[1], -h], [a[0], a[1], h], [b[0], b[1], h]],
            colour,
            |_| [0.0; 2],
        );
        m.flat(
            [[a[0], a[1], -h], [b[0], b[1], h], [b[0], b[1], -h]],
            colour,
            |_| [0.0; 2],
        );
    }
    m
}

fn icosphere(subdivisions: u32) -> Vec<[f32; 3]> {
    let t = (1.0 + 5f32.sqrt()) / 2.0;
    let mut verts: Vec<[f32; 3]> = [
        [-1.0, t, 0.0],
        [1.0, t, 0.0],
        [-1.0, -t, 0.0],
        [1.0, -t, 0.0],
        [0.0, -1.0, t],
        [0.0, 1.0, t],
        [0.0, -1.0, -t],
        [0.0, 1.0, -t],
        [t, 0.0, -1.0],
        [t, 0.0, 1.0],
        [-t, 0.0, -1.0],
        [-t, 0.0, 1.0],
    ]
    .iter()
    .map(|v| Vec3::from_array(*v).normalize().to_array())
    .collect();
    let mut faces: Vec<[u32; 3]> = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    for _ in 0..subdivisions {
        let mut cache = std::collections::HashMap::new();
        let mut mid = |a: u32, b: u32, verts: &mut Vec<[f32; 3]>| -> u32 {
            let key = (a.min(b), a.max(b));
            *cache.entry(key).or_insert_with(|| {
                let (p, q) = (verts[a as usize], verts[b as usize]);
                verts.push(
                    (Vec3::from_array(p) + Vec3::from_array(q))
                        .normalize()
                        .to_array(),
                );
                verts.len() as u32 - 1
            })
        };
        let mut next = Vec::with_capacity(faces.len() * 4);
        for [a, b, c] in faces {
            let ab = mid(a, b, &mut verts);
            let bc = mid(b, c, &mut verts);
            let ca = mid(c, a, &mut verts);
            next.extend_from_slice(&[[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
        }
        faces = next;
    }
    let mut flat = Vec::with_capacity(faces.len() * 3);
    for f in faces {
        for i in f {
            flat.push(verts[i as usize]);
        }
    }
    flat
}

fn sphere_with(
    subdivisions: u32,
    displace: impl Fn([f32; 3]) -> f32,
    colour: impl Fn([f32; 3]) -> [f32; 3],
) -> Mesh {
    let corners = icosphere(subdivisions.saturating_sub(COARSER.get()));
    let mut m = Mesh::default();
    let mut index = std::collections::HashMap::new();
    for p in corners {
        let key = (
            (p[0] * 1e5) as i32,
            (p[1] * 1e5) as i32,
            (p[2] * 1e5) as i32,
        );
        let i = *index.entry(key).or_insert_with(|| {
            let d = displace(p);
            m.vertex(
                [p[0] * d, p[1] * d, p[2] * d],
                colour(p),
                [0.0, (p[1] + 1.0) * 0.5],
            )
        });
        m.indices.push(i);
    }
    m.smooth()
}

/// A boulder broken out of bedded rock: a ball chipped by a few planes into
/// flat faces, its base cut flat to sit on the sand, and its colour banded in
/// strata that wander a little, with a darker parting between beds. Every
/// triangle is flat-shaded, so the faces read as faces.
fn rock(salt: u32) -> Mesh {
    // The chipping planes: normals spread over the sphere, each cutting a
    // little or a lot off its side.
    let planes: Vec<([f32; 3], f32)> = (0..9u32)
        .map(|k| {
            let u = jitter(k, salt) * 2.0 - 1.0;
            let a = jitter(k, salt + 1) * std::f32::consts::TAU;
            let r = (1.0 - u * u).sqrt();
            (
                [r * a.cos(), u * 0.8, r * a.sin()],
                0.80 + 0.17 * jitter(k, salt + 2),
            )
        })
        .collect();
    let radius = |p: [f32; 3]| {
        let mut d: f32 = 1.0;
        for &(n, cut) in &planes {
            let along = p[0] * n[0] + p[1] * n[1] + p[2] * n[2];
            if along > 0.25 {
                d = d.min(cut / along);
            }
        }
        // The flattened base: the plane y = -0.75.
        if p[1] < -0.2 {
            d = d.min(-0.75 / p[1]);
        }
        d
    };
    let tilt = 0.9 * (jitter(1, salt + 9) - 0.5);
    let bed = |q: [f32; 3]| {
        let h = (q[1] + tilt * q[0] + 0.06 * (q[2] * 5.0 + salt as f32).sin()) * 5.0;
        let band = h.floor();
        let v = 0.58 + 0.55 * jitter(band as i32 as u32, salt + 5);
        let parting = 0.68 + 0.32 * ((h - band) * 5.0).min(1.0);
        let warm = 0.94 + 0.14 * jitter(band as i32 as u32, salt + 6);
        let v = v * parting;
        [v * warm, v, v * (1.0 / warm) * 0.98]
    };
    let corners = icosphere(2u32.saturating_sub(COARSER.get()));
    let mut m = Mesh::default();
    for t in corners.as_chunks::<3>().0 {
        let p = t.map(|c| {
            let d = radius(c);
            [c[0] * d, c[1] * d, c[2] * d]
        });
        let aux = [0.0, (p[0][1] + p[1][1] + p[2][1] + 3.0) / 6.0];
        m.facet_tri(p, p.map(bed), aux);
    }
    m
}

/// Every model the scene draws, by name. The order is the order of the draw
/// ranges in [`Library`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Model {
    Sphere,
    Rock0,
    Rock1,
    Rock2,
    Cylinder,
    Cone,
    Box,
    Hex,
    Plane,
    Kelp,
    Tube,
    Capsule,
    Diver,
    DiverHelmet,
    DiverLimb,
    DiverBoot,
    Fish,
    Shark,
    Whale,
    Dolphin,
    Narwhal,
    Penguin,
    Mantle,
    Bell,
    Shaft,
    Capital,
    Break,
    Hull,
    Sail,
    Fan,
    Star,
    Prism,
    Keel,
    Shell,
    Sponge,
    Manta,
    Turtle,
    Submarine,
    Screw,
    /// A hero formation of large intergrown crystal points.
    Crystal,
    /// A cluster of crystal points fanning out of one pocket of rock.
    CrystalCluster,
    /// A branching reef coral: a foot of staghorn or elkhorn, its arms
    /// forking up and out, pale at the tips.
    Coral,
    /// A table coral: a broad, wavy-rimmed plate on a short stem.
    CoralTable,
    /// Finger coral: a clump of upright, blunt-tipped fingers.
    CoralFinger,
    /// A clump of sargassum weed: a flattened raft of fronds with tendrils
    /// trailing below it, floating just under the surface.
    Sargassum,
    /// A frilled oral arm hanging from a jellyfish's bell; the tentacles are
    /// [`Model::Tube`]s.
    JellyArm,
    /// A craggy hydrothermal chimney with a hollow, flared mouth. Scaled up,
    /// it is also the far volcano.
    Vent,
    /// A submarine forest tree: a leaning trunk, forking branches and a
    /// clustered canopy, all one model so a tree costs one instance.
    Tree,
    /// A bushy coral: short, stubby branches packed into a rounded head.
    CoralBush,
    /// A brain coral: a low boulder dome wearing meandering grooves.
    CoralBrain,
    /// A sea anemone: a column ringed by curling, swaying tentacles.
    Anemone,
    /// A clump of sea whips: long, thin gorgonian rods.
    SeaWhip,
    /// A jellyfish's fringe of tentacles, all in the bell's frame: one
    /// instance per animal, bent by the shader from the bell's pulse.
    JellyFringe,
    /// A comb jelly: a small ribbed egg of clear jelly whose comb rows the
    /// shader runs with rainbow light.
    Comb,
    /// A tower of the drowned city: square, stepped back twice in brass
    /// cornices, ribbed with piers and crowned with a spire, its walls a grid
    /// of windows (`city::WINDOWS`). One instance a tower.
    Tower,
    /// The drowned city's round tower: a ribbed drum stepped back once, its
    /// crown a lit glass cupola under a needle.
    Rotunda,
    /// A glass dome on a windowed drum, lit from within, with a lantern on
    /// top: the city's halls and gardens.
    Dome,
    /// A glass walkway between two towers: a tube of lit panes ringed with
    /// brass, from y = 0 to 1 with a radius of 1, for `world::between`.
    Walkway,
    /// A run of the city's great pipes, lying along x from -1 to 1 on its
    /// saddles, flanged, with a riser and a valve wheel.
    Pipework,
    /// A neon roundel on an iron plate, facing +z: a ring with a bar
    /// through it, in the instance's colour.
    Sign,
    /// A stepped art-deco pyramid: four windowed tiers behind brass cornices,
    /// neon at its corners and a beacon on its spire.
    Ziggurat,
    /// A low, wide arcade: two floors of windows, a colonnade along both
    /// faces, a lit glass canopy and a neon marquee above it.
    Arcade,
    /// A riveted works hall with a sawtooth roof of lit skylights, two
    /// smokestacks, pipes and a glowing furnace door.
    Factory,
    /// A round picture palace: a ribbed drum, neon fins round its lower
    /// wall, a projecting glass marquee ringed in light, and a lit cupola.
    Theatre,
    /// A moray eel: a long, flattened body under one fin from neck to tail,
    /// the head blunt, the jaw a little open. Lies along +x, tail at -1.
    Eel,
    /// A gulper eel of the abyss: a whip of a body behind a mouth that is
    /// most of the animal, its tail ending in a lit tip.
    Gulper,
    /// A stingray: a round disc, thin at its rim, and a whip of a tail.
    Ray,
    /// A crab standing on its legs: a broad shell, four pairs of jointed
    /// legs splayed out round it and two claws held forward.
    Crab,
    /// A spiny lobster: carapace, segmented tail fanning at its end, long
    /// antennae swept forward and back, small legs.
    Lobster,
    /// A seal: a spindle of a body, a round head, fore flippers held in,
    /// hind flippers trailing as a fluke.
    Seal,
    /// A sea lion: longer and slimmer than a seal, with a pointed snout and
    /// long winglike fore flippers.
    SeaLion,
    /// A draped marble figure on y = 0, a unit tall, facing +x.
    Statue,
    /// The same figure with its head broken off: the fallen colossus.
    Torso,
    /// The colossus's head, lying apart, a unit across.
    Head,
    /// Bronze sea creatures on their bases (Poly Haven's scans, coloured
    /// from their textures), each a unit tall on y = 0: a shark, a manta
    /// ray and a breaching whale.
    BronzeShark,
    BronzeRay,
    BronzeWhale,
    /// A wreck's cargo (Poly Haven's scans, coloured from their textures),
    /// each a unit tall on y = 0: an iron-bound chest, long along x, and a
    /// barrel standing on its end.
    Chest,
    Barrel,
    /// Dutch ships' hulls as wrecks (Poly Haven's, M2): a unit long, bow to
    /// +x, keel on y = 0, holed, silted and grown over (`wreck`): a fluyt
    /// and two larger ships with their castles.
    WreckFluyt,
    WreckGalleon,
    WreckPinas,
    /// A colonial fort's modules (Poly Haven's Modular Fort 01, M3), in the
    /// kit's own metres, standing on y = 0, centred: a thick rampart 14.6
    /// long on x with its battered outer face to +z, a round corner tower,
    /// a gate in a thinner wall (7.4) and the rampart's end (4.8).
    FortWall,
    FortTower,
    FortGate,
    FortEnd,
    /// A naval gun on its carriage, muzzle to +x, in metres (2.3 long).
    Cannon,
    /// A storage amphora standing on its point, a unit tall.
    Amphora,
    /// A trireme's hull with its bronze ram and some oars, stern -1 to ram +1.
    Trireme,
    /// One bay of an aqueduct: piers, arch and channel, a unit long and tall.
    Aqueduct,
    /// An inscribed stele with a gabled top on a base, a unit tall, face +x.
    Stele,
    /// A mosaic floor of tesserae, two units square.
    Mosaic,
    /// The harbour's broken lighthouse tower, a unit tall.
    Lighthouse,
    /// A patch of seagrass a unit across and tall: strap blades leaning
    /// every way, their tips crusted with epiphytes, swaying by `aux.y`.
    Seagrass,
    /// A red mangrove's prop roots: from a trunk at y = 1 (the surface) they
    /// arch out and down to the floor at y = 0, a unit round, their feet
    /// crusted with oysters and sponges.
    Mangrove,
    /// Two more stands of [`Model::Mangrove`], their roots otherwise
    /// arched, so a row of stands is not one tree repeated.
    Mangrove1,
    Mangrove2,
    /// A glass sponge: a flared vase of pale silica lattice, a unit tall and
    /// about as wide at the rim, its ribs and hoops open so the water shows
    /// through.
    GlassSponge,
    /// The blue hole's wall: an elliptic shaft a unit round and a unit
    /// deep, faced inward, banded with limestone strata, broken by two
    /// overhanging ledges and lipped over the bank at the top.
    HoleWall,
    /// Atlantis' far volcano: a broad, craggy cone with concave flanks,
    /// narrowing all the way up to a crater whose rim dips into a hollow
    /// throat. A unit across at the foot and a unit tall.
    Volcano,
    /// A sea cucumber a unit long along x, warty, tentacles at +x.
    Cucumber,
    /// A sea urchin: a squat test bristling with spines, a unit across.
    Urchin,
    /// A sea pen, a unit tall: a swollen stalk, then a feather of soft
    /// polyp leaves in two rows up its sides.
    SeaPen,
    /// A stalked crinoid, a unit tall: a slender stalk and a crown of ten
    /// feathered arms bowed out and down to sieve the current.
    Crinoid,
    /// A deep-sea anglerfish, two long from tail (-1) to jaw (+1), as the
    /// fish: a great round head, a gaping underslung jaw full of fangs, a
    /// short tapering body and the rod arching over its brow to the lure.
    Angler,
    /// A cluster of rock-salt cubes, about a unit across, the big ones
    /// hoppered: the brine flats' crystals.
    Halite,
    /// A gnarled salt spire a unit tall, flared at the foot, a crater at
    /// its top where the brine seeps out: the brine flats' chimneys.
    SaltChimney,
    /// A band of seep mussels round the edge of a unit circle, to ring a
    /// brine pan.
    Mussels,
    /// A stalactite a unit long, root at y = 0 and point at y = 1 (placed
    /// upside down), flared at the root where it grows out of the rock.
    Stalactite,
    // The drowned museum's (`exhibits`), streamed in as it comes near and
    // dropped once it is left behind: none is in the library the dive
    // starts with ([`Model::is_streamed`]). First the Smithsonian's
    // specimens, each a unit tall on y = 0.
    Mammoth,
    GroundSloth,
    Triceratops,
    Megalodon,
    Archaeopteryx,
    WalrusWhale,
    PilotWhale,
    Tortoise,
    Porcupinefish,
    Murex,
    Diplocaulus,
    StegosaurusSpike,
    Dinictis,
    Trilobite,
    DeerSkull,
    KingCrab,
    Allosaurus,
    Seadragon,
    SharkJaws,
    Isthminia,
    Archaeotherium,
    Hesperocyon,
    Diademodon,
    Meniscotherium,
    Merycoidodon,
    Albertocetus,
    Arktocara,
    Neopteroplax,
    ElephantMolar,
    GloryOfTheSea,
    HarpShell,
    Cowfish,
    SlipperLobster,
    LonghornBeetle,
    SmilodonTooth,
    CockscombOyster,
    SeaLily,
    CauliflowerCoral,
    BlueStarfish,
    StaghornCoral,
    SunflowerStar,
    /// A great whale's skeleton, a unit long, skull to +x.
    WhaleSkeleton,
    /// A painting's canvas: a unit square facing +z, its image's own
    /// coordinates in `aux`.
    Canvas,
    /// A round arch of buff and slate terracotta, springing from x = ±1.
    MuseumArch,
    Pyrite,
    Bismuth,
    Malachite,
    Geode,
    Tourmaline,
}

impl Model {
    pub const ALL: [Model; 158] = [
        Model::Sphere,
        Model::Rock0,
        Model::Rock1,
        Model::Rock2,
        Model::Cylinder,
        Model::Cone,
        Model::Box,
        Model::Hex,
        Model::Plane,
        Model::Kelp,
        Model::Tube,
        Model::Capsule,
        Model::Diver,
        Model::DiverHelmet,
        Model::DiverLimb,
        Model::DiverBoot,
        Model::Fish,
        Model::Shark,
        Model::Whale,
        Model::Dolphin,
        Model::Narwhal,
        Model::Penguin,
        Model::Mantle,
        Model::Bell,
        Model::Shaft,
        Model::Capital,
        Model::Break,
        Model::Hull,
        Model::Sail,
        Model::Fan,
        Model::Star,
        Model::Prism,
        Model::Keel,
        Model::Shell,
        Model::Sponge,
        Model::Manta,
        Model::Turtle,
        Model::Submarine,
        Model::Screw,
        Model::Crystal,
        Model::CrystalCluster,
        Model::Coral,
        Model::CoralTable,
        Model::CoralFinger,
        Model::Sargassum,
        Model::JellyArm,
        Model::Vent,
        Model::Tree,
        Model::CoralBush,
        Model::CoralBrain,
        Model::Anemone,
        Model::SeaWhip,
        Model::JellyFringe,
        Model::Comb,
        Model::Tower,
        Model::Rotunda,
        Model::Dome,
        Model::Walkway,
        Model::Pipework,
        Model::Sign,
        Model::Ziggurat,
        Model::Arcade,
        Model::Factory,
        Model::Theatre,
        Model::Eel,
        Model::Gulper,
        Model::Ray,
        Model::Crab,
        Model::Lobster,
        Model::Seal,
        Model::SeaLion,
        Model::Statue,
        Model::Torso,
        Model::Head,
        Model::BronzeShark,
        Model::BronzeRay,
        Model::BronzeWhale,
        Model::Chest,
        Model::Barrel,
        Model::WreckFluyt,
        Model::WreckGalleon,
        Model::WreckPinas,
        Model::FortWall,
        Model::FortTower,
        Model::FortGate,
        Model::FortEnd,
        Model::Cannon,
        Model::Amphora,
        Model::Trireme,
        Model::Aqueduct,
        Model::Stele,
        Model::Mosaic,
        Model::Lighthouse,
        Model::Seagrass,
        Model::Mangrove,
        Model::Mangrove1,
        Model::Mangrove2,
        Model::GlassSponge,
        Model::HoleWall,
        Model::Volcano,
        Model::Cucumber,
        Model::Urchin,
        Model::SeaPen,
        Model::Crinoid,
        Model::Angler,
        Model::Halite,
        Model::SaltChimney,
        Model::Mussels,
        Model::Stalactite,
        Model::Mammoth,
        Model::GroundSloth,
        Model::Triceratops,
        Model::Megalodon,
        Model::Archaeopteryx,
        Model::WalrusWhale,
        Model::PilotWhale,
        Model::Tortoise,
        Model::Porcupinefish,
        Model::Murex,
        Model::Diplocaulus,
        Model::StegosaurusSpike,
        Model::Dinictis,
        Model::Trilobite,
        Model::DeerSkull,
        Model::KingCrab,
        Model::Allosaurus,
        Model::Seadragon,
        Model::SharkJaws,
        Model::Isthminia,
        Model::Archaeotherium,
        Model::Hesperocyon,
        Model::Diademodon,
        Model::Meniscotherium,
        Model::Merycoidodon,
        Model::Albertocetus,
        Model::Arktocara,
        Model::Neopteroplax,
        Model::ElephantMolar,
        Model::GloryOfTheSea,
        Model::HarpShell,
        Model::Cowfish,
        Model::SlipperLobster,
        Model::LonghornBeetle,
        Model::SmilodonTooth,
        Model::CockscombOyster,
        Model::SeaLily,
        Model::CauliflowerCoral,
        Model::BlueStarfish,
        Model::StaghornCoral,
        Model::SunflowerStar,
        Model::WhaleSkeleton,
        Model::Canvas,
        Model::MuseumArch,
        Model::Pyrite,
        Model::Bismuth,
        Model::Malachite,
        Model::Geode,
        Model::Tourmaline,
    ];

    /// Whether this is one of the drowned city's models, whose triangles
    /// are marked part by part ([`city`]).
    pub fn is_city(self) -> bool {
        matches!(
            self,
            Model::Tower
                | Model::Rotunda
                | Model::Dome
                | Model::Walkway
                | Model::Pipework
                | Model::Sign
                | Model::Ziggurat
                | Model::Arcade
                | Model::Factory
                | Model::Theatre
        )
    }

    pub fn index(self) -> usize {
        self as usize
    }

    /// Whether this is one of the museum's own models, which the renderer
    /// builds only as the museum comes near and drops once it is behind:
    /// every model from the first specimen on.
    pub fn is_streamed(self) -> bool {
        self.index() >= Model::Mammoth.index()
    }

    /// Whether a streamed model is a scan, whose coarser levels the
    /// simplifier measures (`streamed`): the rest are built whole only.
    #[cfg(test)]
    pub fn is_scan(self) -> bool {
        self.is_streamed() && self.index() < Model::WhaleSkeleton.index()
    }

    /// The museum's models, in the order they are streamed in.
    #[cfg(test)]
    pub fn streamed() -> impl Iterator<Item = Model> {
        Model::ALL.into_iter().filter(|m| m.is_streamed())
    }

    fn build(self) -> Mesh {
        let white = |_: f32, _: f32| [1.0; 3];
        let none = |_: f32| [0.0, 0.0];
        match self {
            Model::Sphere => sphere_with(2, |_| 1.0, |_| [1.0; 3]),
            Model::Rock0 | Model::Rock1 | Model::Rock2 => rock(self.index() as u32 * 7 + 3),
            Model::Cylinder => lathe(
                &[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)],
                12,
                |_, _| 1.0,
                white,
                none,
            ),
            Model::Cone => lathe(
                &[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)],
                12,
                |_, _| 1.0,
                white,
                none,
            ),
            Model::Box => extrude(
                &[[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]],
                2.0,
                [1.0; 3],
            ),
            Model::Hex => {
                let hex: Vec<[f32; 2]> = (0..6)
                    .map(|i| {
                        let a = i as f32 / 6.0 * TAU;
                        [a.cos(), a.sin()]
                    })
                    .collect();
                // Stood upright, so the prism's axis is y.
                extrude(&hex, 2.0, [1.0; 3])
                    .map(|p| [p[0], p[2] * 0.5 + 0.5, p[1]], |n| [n[0], n[2], n[1]])
            }
            Model::Plane => {
                let mut m = Mesh::default();
                let a = m.vertex([-1.0, 0.0, -1.0], [1.0; 3], [0.0; 2]);
                let b = m.vertex([1.0, 0.0, -1.0], [1.0; 3], [0.0; 2]);
                let c = m.vertex([1.0, 0.0, 1.0], [1.0; 3], [0.0; 2]);
                let d = m.vertex([-1.0, 0.0, 1.0], [1.0; 3], [0.0; 2]);
                m.quad(a, b, c, d);
                for v in &mut m.vertices {
                    v.normal = [0.0, -1.0, 0.0];
                }
                m
            }
            Model::Kelp => kelp(),
            Model::Tube => lathe(
                &[
                    (1.0, 0.0),
                    (0.85, 0.25),
                    (0.65, 0.5),
                    (0.45, 0.75),
                    (0.30, 0.9),
                    (0.0, 1.0),
                ],
                6,
                |_, _| 1.0,
                white,
                |y| [y, 0.0],
            ),
            Model::Capsule => {
                // Rounded ends of radius 1 on a shaft, from y = 0 to 1 once
                // scaled: limbs and arms are capsules stretched between joints.
                let mut p = vec![(0.0f32, 0.0f32)];
                for i in 1..=4 {
                    let a = i as f32 / 4.0 * PI * 0.5;
                    p.push((a.sin() * 0.25, 0.25 - a.cos() * 0.25));
                }
                for i in 1..4 {
                    let a = i as f32 / 4.0 * PI * 0.5;
                    p.push((a.cos() * 0.25, 0.75 + a.sin() * 0.25));
                }
                p.push((0.0, 1.0));
                lathe(&p, 10, |_, _| 1.0, white, none).scaled([4.0, 1.0, 4.0])
            }
            Model::Diver => diver_body(),
            Model::DiverHelmet => diver_helmet(),
            Model::DiverLimb => diver_limb(),
            Model::DiverBoot => diver_boot(),
            Model::Fish => fish(),
            Model::Shark => shark(),
            Model::Whale => whale(),
            Model::Dolphin => dolphin(false),
            Model::Narwhal => dolphin(true),
            Model::Penguin => penguin(),
            Model::Mantle => mantle(),
            Model::Bell => {
                // A medusa bell: a domed crown, a slight waist and a margin
                // flared into sixteen lappets, the rim the shader lights. The
                // inner shell, the subumbrella, gives the additive glass two
                // layers to glow through; the stomach and gonads are painted
                // by `fs_glass` from the local position rather than modelled,
                // which pays for the lappets' finer ring. `aux.y` runs from
                // the margin (0) to the crown (1): the pulse squeezes the
                // margin hardest (`animate`, kind 5).
                let profile = [
                    (0.97, 0.000),
                    (1.00, 0.035),
                    (0.975, 0.100),
                    (0.925, 0.190),
                    (0.85, 0.290),
                    (0.75, 0.400),
                    (0.62, 0.510),
                    (0.47, 0.610),
                    (0.31, 0.700),
                    (0.15, 0.770),
                    (0.00, 0.800),
                ];
                let radius = |y: f32, a: f32| {
                    let rim = (1.0 - y / 0.10).clamp(0.0, 1.0);
                    1.0 + 0.045 * (a * 16.0).cos() * rim
                };
                let colour = |y: f32, _: f32| {
                    let rim = (1.0 - y / 0.12).clamp(0.0, 1.0);
                    [1.0, 1.0 - 0.06 * rim, 1.0 - 0.02 * rim]
                };
                let mut m = lathe(&profile, 32, radius, colour, |_| [0.0, 0.0]);
                // The subumbrella, a little smaller and lifted, a shade
                // warmer, so the rim reads as two translucent layers.
                m.append(
                    lathe(
                        &profile,
                        16,
                        |_, _| 1.0,
                        |_, _| [1.0, 0.86, 0.90],
                        |_| [0.0, 0.0],
                    )
                    .scaled([0.86, 0.80, 0.86])
                    .map(|p| [p[0], p[1] + 0.04, p[2]], |n| n),
                );
                m.with_aux(|p| [0.0, (p[1] / 0.80).clamp(0.0, 1.0)])
            }
            Model::Shaft => {
                // A Doric shaft with twenty flutes and a slight entasis.
                let rings: Vec<(f32, f32)> = (0..=8)
                    .map(|i| {
                        let y = i as f32 / 8.0;
                        (1.0 - 0.16 * y + 0.03 * (y * PI).sin(), y)
                    })
                    .collect();
                let mut profile = vec![(0.0, 0.0)];
                profile.extend(rings);
                profile.push((0.0, 1.0));
                lathe(
                    &profile,
                    40,
                    |_, a| 1.0 - 0.05 * (a * 20.0).cos().abs().powf(0.5),
                    |_, a| {
                        let v = 0.90 + 0.10 * (a * 20.0).cos();
                        [v, v, v]
                    },
                    |y| [0.0, y],
                )
            }
            Model::Capital => lathe(
                &[
                    (0.0, 0.0),
                    (0.86, 0.0),
                    (1.05, 0.35),
                    (1.25, 0.6),
                    (1.25, 1.0),
                    (0.0, 1.0),
                ],
                16,
                |_, _| 1.0,
                white,
                none,
            ),
            Model::Break => {
                // The jagged top of a broken shaft.
                lathe(
                    &[(0.84, 0.0), (0.7, 0.15), (0.35, 0.05), (0.0, 0.2)],
                    14,
                    |y, a| 1.0 + 0.25 * ((a * 3.0).sin() * (a * 7.0).cos()) * y,
                    white,
                    none,
                )
                .map(
                    |p| {
                        [
                            p[0],
                            p[1] + 0.2 * (p[0] * 5.0).sin() * (p[2] * 4.0).cos(),
                            p[2],
                        ]
                    },
                    |n| n,
                )
            }
            Model::Hull => hull(),
            Model::Sail => sail(),
            Model::Fan => fan(),
            Model::Star => {
                let star: Vec<[f32; 2]> = (0..10)
                    .map(|i| {
                        let a = i as f32 / 10.0 * TAU + PI * 0.5;
                        let r = if i % 2 == 0 { 1.0 } else { 0.38 };
                        [a.cos() * r, a.sin() * r]
                    })
                    .collect();
                extrude(&star, 0.25, [1.0; 3]).laid_flat()
            }
            Model::Prism => extrude(&[[-1.0, 0.0], [1.0, 0.0], [0.0, 1.0]], 2.0, [1.0; 3]),
            Model::Keel => keel(),
            Model::Manta => manta(),
            Model::Turtle => turtle(),
            Model::Submarine => submarine(),
            Model::Screw => screw(),
            Model::Shell => {
                // One valve of a giant clam: a scalloped half-dome, ridged.
                let mut p = Vec::new();
                for i in 0..=6 {
                    let a = i as f32 / 6.0 * PI * 0.5;
                    p.push((a.cos(), a.sin() * 0.55));
                }
                p.reverse();
                p.insert(0, (0.0, 0.55));
                p.dedup();
                p.reverse();
                lathe(
                    &p,
                    18,
                    |_, a| 1.0 + 0.08 * (a * 6.0).sin().abs(),
                    |_, a| {
                        let v = 0.8 + 0.2 * (a * 12.0).cos();
                        [v, v, v * 0.95]
                    },
                    none,
                )
            }
            Model::Sponge => sponge(),
            Model::Crystal => crystal(),
            Model::CrystalCluster => crystal_cluster(),
            Model::Coral => coral(),
            Model::CoralTable => coral_table(),
            Model::CoralFinger => coral_finger(),
            Model::Sargassum => sargassum(),
            Model::JellyArm => jelly_arm(),
            Model::Vent => vent(),
            Model::Tree => tree(),
            Model::CoralBush => coral_bush(),
            Model::CoralBrain => coral_brain(),
            Model::Anemone => anemone(),
            Model::SeaWhip => sea_whip(),
            Model::JellyFringe => jelly_fringe(),
            Model::Comb => comb(),
            Model::Tower => tower(),
            Model::Rotunda => rotunda(),
            Model::Dome => dome(),
            Model::Walkway => walkway(),
            Model::Pipework => pipework(),
            Model::Sign => sign(),
            Model::Ziggurat => ziggurat(),
            Model::Arcade => arcade(),
            Model::Factory => factory(),
            Model::Theatre => theatre(),
            Model::Eel => eel(false),
            Model::Gulper => eel(true),
            Model::Ray => ray(),
            Model::Crab => crab(),
            Model::Lobster => lobster(),
            Model::Seal => seal(false),
            Model::SeaLion => seal(true),
            Model::Statue => cast(SOPHOCLES, statue(true)),
            Model::Torso => cast(BELVEDERE_TORSO, statue(false)),
            Model::Head => cast(BEARDED_HEAD, colossal_head()),
            Model::BronzeShark => cast(BRONZE_SHARK, plinth_post()),
            Model::BronzeRay => cast(BRONZE_RAY, plinth_post()),
            Model::BronzeWhale => cast(BRONZE_WHALE, plinth_post()),
            Model::Chest => cast_creased(TREASURE_CHEST, plinth_post(), 0.5),
            Model::Barrel => cast_creased(BARREL, plinth_post(), 0.5),
            // Each holed in its own places along her sides, (x, y, side, radius).
            Model::WreckFluyt => wreck(
                WRECK_FLUYT,
                &[[0.10, 0.11, 1.0, 0.06], [-0.05, 0.12, -1.0, 0.05]],
            ),
            Model::WreckGalleon => wreck(
                WRECK_GALLEON,
                &[[-0.05, 0.11, -1.0, 0.065], [0.18, 0.12, 1.0, 0.05]],
            ),
            Model::FortWall => drowned(cast_creased(FORT_WALL, upright(FORT_WALL), 0.6)),
            Model::FortTower => drowned(cast_creased(FORT_TOWER, upright(FORT_TOWER), 0.6)),
            Model::FortGate => drowned(cast_creased(FORT_GATE, upright(FORT_GATE), 0.6)),
            Model::FortEnd => drowned(cast_creased(FORT_END, upright(FORT_END), 0.6)),
            Model::Cannon => drowned(cast_creased(CANNON, upright(CANNON), 0.6)),
            Model::WreckPinas => wreck(
                WRECK_PINAS,
                &[[0.05, 0.11, 1.0, 0.07], [-0.2, 0.12, 1.0, 0.045]],
            ),
            Model::Amphora => amphora(),
            Model::Trireme => trireme(),
            Model::Aqueduct => aqueduct(),
            Model::Stele => stele(),
            Model::Mosaic => mosaic(),
            Model::Lighthouse => lighthouse(),
            Model::Seagrass => seagrass(),
            Model::Mangrove => mangrove(0),
            Model::Mangrove1 => mangrove(1),
            Model::Mangrove2 => mangrove(2),
            Model::GlassSponge => glass_sponge(),
            Model::HoleWall => hole_wall(),
            Model::Volcano => volcano(),
            Model::Cucumber => cucumber(),
            Model::Urchin => urchin(),
            Model::SeaPen => sea_pen(),
            Model::Crinoid => crinoid(),
            Model::Angler => angler(),
            Model::Halite => halite(),
            Model::SaltChimney => salt_chimney(),
            Model::Mussels => mussels(),
            Model::Stalactite => stalactite(),
            #[cfg(test)]
            Model::WhaleSkeleton => exhibits::whale_skeleton(),
            #[cfg(test)]
            Model::Canvas => exhibits::canvas(),
            #[cfg(test)]
            Model::MuseumArch => exhibits::arch(),
            #[cfg(test)]
            Model::Pyrite => exhibits::pyrite(),
            #[cfg(test)]
            Model::Bismuth => exhibits::bismuth(),
            #[cfg(test)]
            Model::Malachite => exhibits::malachite(),
            #[cfg(test)]
            Model::Geode => exhibits::geode(),
            #[cfg(test)]
            Model::Tourmaline => exhibits::tourmaline(),
            #[cfg(test)]
            _ => exhibits::specimen(exhibits::scan(self)),
            // The museum's are never built while the dive runs: they come
            // in baked ([`baked`]).
            #[cfg(not(test))]
            _ => unreachable!("{self:?} is baked"),
        }
    }
}

/// A crystal point from `base` to `tip`, `radius` thick at its foot: a
/// tapered, ridged prism with a pyramidal termination, its facets given their
/// own flat normals and their own colours. The colours run from a deep violet
/// foot through a saturated middle to a warm white tip, with each facet a
/// little brighter or cooler than its neighbours, so the additive glass
/// shader gets its facets from the vertices alone.
#[allow(clippy::too_many_arguments)]
fn crystal_point(
    m: &mut Mesh,
    base: [f32; 3],
    tip: [f32; 3],
    radius: f32,
    phase: f32,
    foot: [f32; 3],
    crown: [f32; 3],
    seed: u32,
) {
    // Twelve sides with every other one pulled in: six broad faces, each
    // broken by a ridge down its length so a big point never reads as a flat
    // oval. Coarser, they halve to eight.
    let sides = fewer(12, 8);
    let axis = Vec3::from_array(tip) - Vec3::from_array(base);
    let length = axis.length().max(1e-4);
    let up = axis / length;
    let reference = if up.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let across = up.cross(reference).normalize_or_zero();
    let through = across.cross(up);
    let mid = [
        (foot[0] * 1.8 + 0.12).min(1.0),
        foot[1] * 1.8 + 0.05,
        (foot[2] * 0.7 + 0.55).min(1.0),
    ];
    let shade = |t: f32, facet: usize| {
        let t = t.clamp(0.0, 1.0);
        let body = if t < 0.55 {
            mix3(foot, mid, t / 0.55)
        } else {
            mix3(
                mid,
                crown,
                ((t - 0.55) / 0.45).powi(2) * 0.75 + (t - 0.55) / 0.45 * 0.25,
            )
        };
        // Alternate facets catch the light differently: the refraction a real
        // crystal shows even where nothing else lights it.
        let grain = jitter(seed, 30 + facet as u32);
        let gain = 0.78 + 0.36 * grain + 0.07 * (facet as f32 * 2.4 + seed as f32).sin();
        let warm = (grain - 0.5) * 0.10;
        [
            (body[0] * gain + warm).clamp(0.0, 1.0),
            (body[1] * gain).clamp(0.0, 1.0),
            (body[2] * gain - warm * 0.5).clamp(0.0, 1.0),
        ]
    };
    let angle = |s: usize| phase + s as f32 / sides as f32 * TAU;
    let ridge = |s: usize| 1.0 - 0.07 * (s % 2) as f32 - 0.04 * jitter(seed, 40 + s as u32);
    // The point wanders a little off its axis as it grows, so its broad faces
    // break into bands of different normals instead of one long, flat plane.
    let wander = |t: f32| {
        (across * (t * 3.7 + seed as f32 * 0.6).sin()
            + through * (t * 4.3 + seed as f32 * 0.7).cos())
            * (radius * 0.09)
    };
    let ring = |t: f32, r: f32, s: usize| {
        let c = Vec3::from_array(base) + up * (length * t) + wander(t);
        let a = angle(s);
        let rr = radius * r * ridge(s);
        (c + (across * a.cos() + through * a.sin()) * rr).to_array()
    };
    // A foot a little inside the rock, growth rings along the body with a
    // bulge midway, then the point.
    let lower = -0.10;
    let top = 0.74 + 0.10 * jitter(seed, 6);
    let top_r = 0.78 + 0.06 * jitter(seed, 7);
    let rings = [
        (lower, 1.0),
        (0.10 + 0.06 * jitter(seed, 1), 1.0),
        (0.28 + 0.06 * jitter(seed, 2), 1.0),
        (0.46 + 0.06 * jitter(seed, 3), 0.98),
        (0.62 + 0.06 * jitter(seed, 4), 0.94),
        (top, top_r),
    ];
    for s in 0..sides {
        let t = (s + 1) % sides;
        for w in rings.windows(2) {
            let (t0, r0) = w[0];
            let (t1, r1) = w[1];
            let p = [
                ring(t0, r0, s),
                ring(t1, r1, s),
                ring(t1, r1, t),
                ring(t0, r0, t),
            ];
            let c = [shade(t0, s), shade(t1, s), shade(t1, t), shade(t0, t)];
            m.facet(p, c, [0.0, t1]);
        }
    }
    // The termination: a spire a little off the axis, so no two points end
    // alike.
    let lean = radius * 0.22;
    let point = Vec3::from_array(tip)
        + across * ((seed as f32 * 0.7 + phase).cos() * lean)
        + through * ((seed as f32 * 0.7 + phase).sin() * lean);
    for s in 0..sides {
        let t = (s + 1) % sides;
        let p = [ring(top, top_r, s), ring(top, top_r, t), point.to_array()];
        let c = [shade(top, s), shade(top, t), crown];
        m.facet_tri(p, c, [1.0, 1.0]);
    }
    // A cap buried in the rock, so the point is a closed solid.
    let centre = (Vec3::from_array(base) + up * (length * lower) + wander(lower)).to_array();
    for s in 0..sides {
        let t = (s + 1) % sides;
        let p = [centre, ring(lower, 1.0, t), ring(lower, 1.0, s)];
        m.facet_tri(p, [foot, foot, foot], [0.0, 0.0]);
    }
}

/// The gallery's hero: a large point intergrown with three smaller ones, the
/// tallest near the middle, so the formation reads as crystals rather than as
/// one broad face.
fn crystal() -> Mesh {
    let mut m = Mesh::default();
    let foot = [0.12, 0.035, 0.34];
    let crown = [1.0, 0.92, 0.78];
    crystal_point(
        &mut m,
        [0.0, -0.03, 0.0],
        [0.06, 0.97, -0.06],
        0.62,
        0.35,
        foot,
        crown,
        7,
    );
    crystal_point(
        &mut m,
        [0.32, -0.02, 0.12],
        [0.82, 0.60, 0.32],
        0.42,
        1.15,
        [0.10, 0.03, 0.30],
        [0.86, 0.82, 0.98],
        8,
    );
    crystal_point(
        &mut m,
        [-0.30, -0.02, 0.14],
        [-0.66, 0.48, 0.34],
        0.30,
        2.05,
        [0.09, 0.03, 0.26],
        [0.82, 0.80, 1.0],
        9,
    );
    crystal_point(
        &mut m,
        [0.08, -0.02, 0.24],
        [0.20, 0.34, 0.58],
        0.20,
        2.8,
        [0.08, 0.025, 0.24],
        [0.80, 0.80, 1.0],
        10,
    );
    m
}

/// The gallery's satellites: a handful of points of different sizes and
/// bearings growing from one pocket, the tallest near the middle.
fn crystal_cluster() -> Mesh {
    // A point's base, tip and thickness, its facet phase and seed, and the
    // colour of its termination.
    type Point = ([f32; 3], [f32; 3], f32, f32, u32, [f32; 3]);
    let mut m = Mesh::default();
    let foot = [0.07, 0.025, 0.22];
    let points: [Point; 7] = [
        (
            [0.0, -0.06, 0.0],
            [0.05, 0.94, 0.08],
            0.30,
            0.4,
            21,
            [1.0, 0.94, 0.86],
        ),
        (
            [-0.18, 0.0, 0.04],
            [-0.54, 0.50, -0.06],
            0.17,
            0.9,
            22,
            [0.86, 0.84, 1.0],
        ),
        (
            [0.17, 0.0, 0.05],
            [0.52, 0.66, 0.18],
            0.20,
            1.5,
            23,
            [1.0, 0.90, 0.82],
        ),
        (
            [0.01, 0.0, 0.17],
            [0.16, 0.40, 0.56],
            0.13,
            2.1,
            24,
            [0.80, 0.80, 1.0],
        ),
        (
            [-0.09, 0.0, -0.16],
            [-0.22, 0.34, -0.52],
            0.12,
            2.7,
            25,
            [0.84, 0.84, 1.0],
        ),
        (
            [0.25, 0.0, -0.12],
            [0.40, 0.32, 0.10],
            0.10,
            3.3,
            26,
            [0.90, 0.86, 1.0],
        ),
        (
            [-0.27, 0.0, -0.09],
            [-0.34, 0.25, 0.28],
            0.09,
            3.9,
            27,
            [0.84, 0.82, 1.0],
        ),
    ];
    for (base, tip, radius, phase, seed, crown) in points {
        crystal_point(&mut m, base, tip, radius, phase, foot, crown, seed);
    }
    m
}

/// Blend two colours.
fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

fn kelp() -> Mesh {
    // Giant kelp: a thin stipe with a blade at every node, each node turned
    // about two fifths of a turn from the last so the blades spiral round
    // it. Each blade is a ruffled lance on a short float, leaning up and out,
    // longer and paler toward the canopy. Lengths and angles wander from node
    // to node, so no two parts of the plant repeat.
    let mut m = Mesh::default();
    let segments = fewer(12, 4);
    let mut previous: Option<(u32, u32)> = None;
    let bend = |y: f32| [0.025 * (y * 4.1).sin(), 0.018 * (y * 2.3 + 1.0).sin()];
    for i in 0..=segments {
        let y = i as f32 / segments as f32;
        let [bx, bz] = bend(y);
        let w = 0.006;
        let shade = [0.42 + 0.2 * y; 3];
        let a = m.vertex([bx - w, y, bz], shade, [0.0, y]);
        let b = m.vertex([bx + w, y, bz], shade, [0.0, y]);
        if let Some((pa, pb)) = previous {
            m.quad(pa, pb, b, a);
        }
        previous = Some((a, b));
    }
    let nodes = fewer(12, 5);
    let steps = fewer(3, 2);
    for k in 0..nodes {
        let r = |n: u32| jitter(k as u32, 9100 + n);
        let y0 = 0.06 + 0.92 * (k as f32 + 0.3 * r(0)) / nodes as f32;
        let [bx, bz] = bend(y0);
        // Streamed down-current (the plant's +x), fanning either side.
        let turn = (r(1) - 0.5) * 2.4 + if k % 2 == 0 { 0.3 } else { -0.3 };
        let (s, c) = turn.sin_cos();
        let long = (0.12 + 0.14 * y0) * (0.75 + 0.5 * r(2));
        let wide = 0.010 + 0.006 * r(3);
        let lean = 0.85 + 0.45 * r(4);
        let mut last: Option<(u32, u32)> = None;
        for j in 0..=steps {
            let t = j as f32 / steps as f32;
            // Out along the blade, rising as it goes and curling over a
            // little at the tip.
            let out = 0.01 + long * t * lean.sin();
            let up = long * t * lean.cos() - 0.25 * long * t * t * (1.0 - lean.cos());
            let half = wide * (PI * (0.15 + 0.80 * t)).sin().max(0.0).powf(0.7);
            // The ruffle: the blade's two edges ride up and down out of step.
            let ruffle = 0.007 * (t * 13.0 + r(5) * 6.0).sin();
            let centre = [bx + c * out, y0 + up, bz + s * out];
            let across = [-s * half, ruffle, c * half];
            let tone = 0.68 + 0.32 * y0 + 0.12 * t;
            let colour = [tone, tone, tone * (0.9 + 0.2 * t)];
            let h = (y0 + up).min(1.0);
            let a = m.vertex(
                [
                    centre[0] - across[0],
                    centre[1] - across[1],
                    centre[2] - across[2],
                ],
                colour,
                [0.0, h],
            );
            let b = m.vertex(
                [
                    centre[0] + across[0],
                    centre[1] + across[1],
                    centre[2] + across[2],
                ],
                colour,
                [0.0, h],
            );
            if let Some((pa, pb)) = last {
                m.quad(pa, pb, b, a);
            }
            last = Some((a, b));
        }
        // The gas float the blade grows from, holding it up: a small gold
        // bead at the stipe, its six corners shared (the kelp is many, and
        // its vertices are what the binning pays for).
        let bead = [bx + c * 0.012, y0, bz + s * 0.012];
        let size = [0.005, 0.008, 0.005];
        let float = [1.5, 1.3, 0.7];
        let corners = [
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [-1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
        ]
        .map(|d: [f32; 3]| {
            let q = [0, 1, 2].map(|i| bead[i] + d[i] * size[i]);
            m.vertex(q, float, [0.0, q[1].min(1.0)])
        });
        for q in 0..4 {
            let (p, n) = (corners[q], corners[(q + 1) % 4]);
            m.tri(p, n, corners[4]);
            m.tri(n, p, corners[5]);
        }
    }
    m.smooth()
}

/// Countershading: dark along the back, pale underneath.
fn countershade(back: f32, belly: f32) -> impl Fn(f32, f32) -> [f32; 3] {
    move |_, up| {
        let t = (up * 0.5 + 0.5).clamp(0.0, 1.0);
        let v = belly + (back - belly) * t;
        [v, v, v]
    }
}

fn fish() -> Mesh {
    // Length 2 from tail (-1) to snout (+1), so instances scale by half a length.
    let mut m = loft(
        -0.75,
        1.0,
        8,
        7,
        |x| {
            let t = (x + 0.75) / 1.75;
            let h = 0.26 * (t * PI).sin().powf(0.7) + 0.02;
            (0.0, h, h * 0.9, h * 0.45)
        },
        countershade(0.55, 1.45),
    );
    let tail = extrude(
        &[[-0.70, 0.0], [-1.05, 0.30], [-0.92, 0.0], [-1.05, -0.30]],
        0.01,
        [0.8; 3],
    );
    let dorsal = extrude(
        &[[-0.25, 0.20], [0.25, 0.22], [-0.15, 0.40]],
        0.01,
        [0.6; 3],
    );
    let anal = extrude(
        &[[-0.50, -0.12], [-0.25, -0.16], [-0.52, -0.28]],
        0.01,
        [0.9; 3],
    );
    let pectoral = extrude(
        &[[0.35, -0.05], [0.10, -0.08], [0.18, -0.20]],
        0.01,
        [0.9; 3],
    )
    .map(|p| [p[0], p[1], p[2] + 0.10], |n| n);
    for part in [tail, dorsal, anal, pectoral] {
        m.append(part);
    }
    m.with_aux(|p| [p[0], 0.0])
}

fn shark() -> Mesh {
    let mut m = loft(
        -0.80,
        1.0,
        14,
        10,
        |x| {
            let t = (x + 0.8) / 1.8;
            let h =
                0.17 * (t * PI).sin().powf(0.8) * (1.0 - 0.4 * ((x - 0.6).max(0.0) / 0.4)) + 0.015;
            (0.0, h, h * 0.85, h * 0.85)
        },
        countershade(0.75, 1.6),
    );
    // The long upper lobe of the tail, the tall first dorsal, rigid pectorals.
    let tail = extrude(
        &[[-0.75, 0.0], [-1.10, 0.36], [-0.95, 0.02], [-1.0, -0.17]],
        0.012,
        [0.75; 3],
    );
    let dorsal = extrude(
        &[[-0.10, 0.12], [0.20, 0.13], [-0.06, 0.40]],
        0.012,
        [0.7; 3],
    );
    let second = extrude(
        &[[-0.55, 0.06], [-0.45, 0.06], [-0.53, 0.13]],
        0.010,
        [0.7; 3],
    );
    let fin = extrude(
        &[[0.25, -0.05], [0.42, -0.06], [0.05, -0.30]],
        0.010,
        [0.9; 3],
    );
    let left = fin.clone().map(|p| [p[0], p[1], p[2] + 0.10], |n| n);
    let right = fin.map(|p| [p[0], p[1], p[2] - 0.10], |n| n);
    for part in [tail, dorsal, second, left, right] {
        m.append(part);
    }
    m.with_aux(|p| [p[0], 0.0])
}

/// A North Atlantic right whale, one unit long with the snout at +0.5: a third
/// of it head, a narrow arched rostrum, a huge bowed lower lip, broad paddle
/// flippers, no dorsal fin, and pale callosities on the head.
fn whale() -> Mesh {
    let mut m = loft(
        -0.47,
        0.50,
        22,
        14,
        |x| {
            let smooth = |a: f32, b: f32, v: f32| {
                let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            };
            // The back: deep but narrow at the tail stock, broad over the
            // body, dipping behind the blowholes, then the narrow rostrum
            // arching down.
            let mut top = 0.034 + (0.105 - 0.034) * smooth(-0.47, -0.10, x);
            top += (0.080 - top) * smooth(0.10, 0.22, x);
            if x > 0.22 {
                let a = (x - 0.22) / 0.30;
                top = 0.080 * (1.0 - a * a).max(0.0).sqrt().max(0.12);
            }
            // The belly, and under the head the great bowed lower lip.
            let mut bottom = 0.028 + (0.100 - 0.028) * smooth(-0.47, -0.10, x);
            let a = (x - 0.30) / 0.23;
            bottom = bottom.max(0.130 * (1.0 - a * a).max(0.0).sqrt());
            if x > 0.48 {
                bottom = bottom.min(0.03);
            }
            // The tail stock flattened side to side, as a whale's is.
            let girth = 0.35 + 0.65 * smooth(-0.44, -0.15, x);
            (
                0.0,
                top.max(0.010),
                bottom.max(0.010),
                (top + bottom) * 0.48 * girth,
            )
        },
        |x, up| {
            // Black, with the crusted pale callosities about the head.
            let callus = x > 0.25 && ((x * 90.0).sin() * (up * 13.0).cos() > 0.55) && up > 0.3;
            let chin = x > 0.32 && up < -0.6 && (x * 70.0).cos() > 0.3;
            if callus || chin {
                [5.5, 5.4, 4.8]
            } else {
                [0.9, 0.9, 0.95]
            }
        },
    );
    // Horizontal flukes, broad and swept back to pointed tips with a notch
    // between them, each lobe its own plate; a broad paddle flipper on each
    // side.
    let lobe = |side: f32| {
        let mut outline = vec![
            [-0.43, 0.0],
            [-0.50, side * 0.07],
            [-0.60, side * 0.22],
            [-0.565, side * 0.225],
            [-0.53, side * 0.11],
            [-0.535, side * 0.015],
        ];
        // Wound the same way round on both sides.
        if side < 0.0 {
            outline.reverse();
        }
        // The tips a little raised, so the flukes show some depth from
        // the side rather than a line.
        extrude(&outline, 0.012, [0.9; 3])
            .laid_flat()
            .map(|p| [p[0], p[1] + p[2].abs() * 0.15, p[2]], |n| n)
    };
    let flukes = lobe(1.0);
    m.append(lobe(-1.0));
    let flipper = extrude(
        &[[0.20, 0.0], [0.08, 0.0], [0.04, -0.10], [0.12, -0.13]],
        0.012,
        [0.9; 3],
    );
    let left = flipper
        .clone()
        .map(|p| [p[0], p[1] - 0.05, p[2] + 0.09], |n| n);
    let right = flipper.map(|p| [p[0], p[1] - 0.05, p[2] - 0.09], |n| n);
    for part in [flukes, left, right] {
        m.append(part);
    }
    m.with_aux(|p| [p[0] * 2.0, 0.0])
}

fn dolphin(narwhal: bool) -> Mesh {
    let mut m = loft(
        -0.47,
        if narwhal { 0.46 } else { 0.52 },
        18,
        12,
        move |x| {
            let t = (x + 0.47) / 0.95;
            let mut h = 0.085 * (t * PI).sin().powf(0.6) + 0.008;
            if !narwhal && x > 0.38 {
                h = 0.020; // the beak
            }
            (0.0, h, h * 0.95, h * 0.9)
        },
        countershade(0.75, 1.5),
    );
    let flukes = extrude(
        &[[-0.42, 0.0], [-0.54, 0.10], [-0.49, 0.0], [-0.54, -0.10]],
        0.008,
        [0.8; 3],
    )
    .laid_flat();
    let flipper = extrude(
        &[[0.22, -0.04], [0.14, -0.05], [0.10, -0.12]],
        0.008,
        [0.9; 3],
    );
    let left = flipper.clone().map(|p| [p[0], p[1], p[2] + 0.06], |n| n);
    let right = flipper.map(|p| [p[0], p[1], p[2] - 0.06], |n| n);
    for part in [flukes, left, right] {
        m.append(part);
    }
    if narwhal {
        // The spiral tusk, as a long thin cone out of the upper lip.
        let tusk = lathe(
            &[(0.0, 0.0), (0.010, 0.0), (0.004, 0.46), (0.0, 0.48)],
            6,
            |_, _| 1.0,
            |_, _| [6.0, 5.7, 4.8],
            |_| [0.0; 2],
        )
        .map(
            |p| [p[1] + 0.44, p[0] + 0.005, p[2]],
            |n| [n[1], n[0], n[2]],
        );
        m.append(tusk);
    } else {
        let fin = extrude(
            &[[-0.08, 0.06], [0.07, 0.07], [-0.12, 0.175]],
            0.008,
            [0.75; 3],
        );
        m.append(fin);
    }
    m.with_aux(|p| [p[0] * 2.0, 0.0])
}

/// A sponge: a barrel open at the top, its rim rolled into a dark throat,
/// ridges twisting up its wall. Stretched thin it is a tube sponge, so the
/// shape stays near a cylinder and the ridges are what give it its grain.
/// The profile runs up the outside and back down the inside, whose own
/// heights mark it for the dark.
fn sponge() -> Mesh {
    const INSIDE: [f32; 2] = [0.85, 0.3];
    lathe(
        &[
            (0.8, 0.0),
            (1.0, 0.5),
            (0.9, 0.95),
            (0.75, 1.0),
            (0.55, INSIDE[0]),
            (0.4, INSIDE[1]),
        ],
        16,
        |y, a| 1.0 + 0.12 * y.min(1.0) * (a * 7.0 + y * 1.5).cos(),
        |y, a| {
            if y > 0.95 || INSIDE.contains(&y) {
                [0.4, 0.35, 0.3]
            } else {
                // Paler on the ridges, the grooves between them shaded.
                [0.85 + 0.15 * (a * 7.0 + y * 1.5).cos(); 3]
            }
        },
        |y| [0.0, y],
    )
}

fn penguin() -> Mesh {
    // A torpedo of a body tapering to a short tail, a neck, and a round
    // head carried a little high, from tail (-x) to beak (+x).
    let body = |x: f32| 0.12 * (1.0 - ((x + 0.04) / 0.38).powi(2)).max(0.0).sqrt();
    let head = |x: f32| 0.075 * (1.0 - ((x - 0.31) / 0.11).powi(2)).max(0.0).sqrt();
    let mut m = loft(
        -0.42,
        0.42,
        18,
        10,
        move |x| {
            let (b, h) = (body(x), head(x));
            let r = b.max(h).max(0.008);
            // The head's share lifts the middle of the section.
            let lift = if h > b {
                0.02 * (h - b) / h.max(1e-3)
            } else {
                0.0
            };
            (lift, r, r * 0.95, r * 0.92)
        },
        |x, up| {
            // A white front up to the throat, a black back and head, and
            // the gold patches either side of the neck.
            if x > 0.21 && x < 0.30 && up > -0.35 && up < 0.3 {
                [5.5, 3.6, 0.9]
            } else if up < 0.12 && x < 0.27 || up < -0.55 && x < 0.33 {
                [7.8, 7.8, 7.5]
            } else {
                [0.6, 0.6, 0.7]
            }
        },
    );
    // A short dagger of a beak, its lower half orange.
    let beak = lathe(
        &[(0.0, 0.0), (0.016, 0.0), (0.0, 0.075)],
        6,
        |_, _| 1.0,
        |_, a| {
            if a.sin() < 0.0 {
                [6.0, 3.2, 1.0]
            } else {
                [1.5; 3]
            }
        },
        |_| [0.0; 2],
    )
    .map(
        |p| [p[1] + 0.405, p[0] + 0.022 - p[1] * 0.12, p[2]],
        |n| [n[1], n[0], n[2]],
    );
    m.append(beak);
    // The feet, trailed behind under the tail as it swims.
    for side in [-1.0f32, 1.0] {
        m.append(rod(
            [-0.33, -0.035, side * 0.03],
            [-0.43, -0.04, side * 0.04],
            0.014,
            0.009,
            [2.4, 2.2, 2.2],
        ));
    }
    m.with_aux(|p| [p[0] * 2.0, 0.0])
}

/// A tapered rod from `a` to `b`, closed at both ends: hoses, pipes and
/// valves. The radius is `r0` at `a` and `r1` at `b`.
fn rod(a: [f32; 3], b: [f32; 3], r0: f32, r1: f32, colour: [f32; 3]) -> Mesh {
    let d = Vec3::from_array(b) - Vec3::from_array(a);
    let length = d.length().max(1e-5);
    let y = d / length;
    let reference = if y.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let x = y.cross(reference).normalize_or_zero();
    let z = x.cross(y);
    lathe(
        &[(0.0, 0.0), (r0, 0.0), (r1, 1.0), (0.0, 1.0)],
        6,
        |_, _| 1.0,
        move |_, _| colour,
        |_| [0.0; 2],
    )
    .map(
        move |p| {
            let q = x * p[0] + y * (p[1] * length) + z * p[2];
            [a[0] + q.x, a[1] + q.y, a[2] + q.z]
        },
        move |n| {
            let q = x * n[0] + y * n[1] + z * n[2];
            [q.x, q.y, q.z]
        },
    )
}

/// One knot of a [`tube`]: where its centre is, how thick it is there, its
/// colour and its animation coordinates.
#[derive(Clone, Copy)]
struct Knot {
    at: Vec3,
    radius: f32,
    colour: [f32; 3],
    aux: [f32; 2],
}

/// A tube through `knots`, closed at its first and rounded off just past its
/// last, its rings turned along the path by parallel transport so a curved
/// limb does not twist: a coral's branch, an anemone's tentacle, a sea whip.
/// `segments` round, coarsening to `least`. Each ring is shared by the two
/// spans either side of it, so a bent limb is one smooth surface rather than
/// straight pieces meeting at a crease.
fn tube(knots: &[Knot], segments: usize, least: usize) -> Mesh {
    let segments = fewer(segments, least);
    let mut m = Mesh::default();
    let n = knots.len();
    let along = |i: usize| {
        let a = knots[i.saturating_sub(1)].at;
        let b = knots[(i + 1).min(n - 1)].at;
        (b - a).normalize_or(Vec3::Y)
    };
    let first = along(0);
    let reference = if first.y.abs() < 0.9 {
        Vec3::Y
    } else {
        Vec3::X
    };
    let mut x = first.cross(reference).normalize();
    let ring = |m: &mut Mesh, centre: Vec3, t: Vec3, x: Vec3, r: f32, k: &Knot| {
        let z = x.cross(t);
        (0..segments)
            .map(|s| {
                let a = s as f32 / segments as f32 * TAU;
                let p = centre + (x * a.cos() + z * a.sin()) * r;
                m.vertex(p.to_array(), k.colour, k.aux)
            })
            .collect::<Vec<u32>>()
    };
    let foot = m.vertex(knots[0].at.to_array(), knots[0].colour, knots[0].aux);
    let mut rings = Vec::with_capacity(n + 1);
    let mut t = first;
    for (i, k) in knots.iter().enumerate() {
        t = along(i);
        x = (x - t * x.dot(t)).normalize_or(x);
        rings.push(ring(&mut m, k.at, t, x, k.radius, k));
    }
    // The rounded end: one narrower ring a little past the last knot, then
    // its pole.
    let last = knots[n - 1];
    rings.push(ring(
        &mut m,
        last.at + t * last.radius * 0.55,
        t,
        x,
        last.radius * 0.8,
        &last,
    ));
    let tip = m.vertex(
        (last.at + t * last.radius * 1.05).to_array(),
        last.colour,
        last.aux,
    );
    for s in 0..segments {
        let u = (s + 1) % segments;
        m.tri(foot, rings[0][s], rings[0][u]);
        for w in rings.windows(2) {
            m.quad(w[0][s], w[1][s], w[1][u], w[0][u]);
        }
        let end = &rings[rings.len() - 1];
        m.tri(end[s], tip, end[u]);
    }
    m.smooth()
}

/// How a branching coral grows: how many trunks leave its foot, how often
/// and how widely they fork, how they taper and how hard they turn up
/// toward the light.
struct Habit {
    /// Trunks out of the foot.
    trunks: usize,
    /// Forks below each trunk at full detail.
    depth: u32,
    /// Children at each fork.
    forks: usize,
    /// The chance a limb forks at all, so no two colonies' crowns match.
    fork_chance: f32,
    /// A trunk's length, and each generation's length as a share of its
    /// parent's.
    length: f32,
    shrink: f32,
    /// A trunk's radius at its foot, and the share it keeps to its end.
    radius: f32,
    taper: f32,
    /// How far the trunks lean out from upright, and the children from their
    /// parent, in radians.
    spread: f32,
    fork_angle: f32,
    /// How much each limb bends up toward the vertical along its length.
    rise: f32,
    /// Sides round a trunk, and round a twig at the tips.
    sides: usize,
    twig_sides: usize,
    salt: u32,
}

/// Grow one limb of a branching coral from `start` along `dir`, and its
/// children after it. Its colour runs from the colony's shaded `foot` to its
/// pale growing tips, each tip a little different. Coarser, the forks go
/// from the tips inward and each limb that no longer forks reaches as far as
/// its children would have, so the colony keeps its size and outline.
#[allow(clippy::too_many_arguments)]
fn grow(
    m: &mut Mesh,
    habit: &Habit,
    start: Vec3,
    dir: Vec3,
    length: f32,
    radius: f32,
    level: u32,
    foot: [f32; 3],
    count: &mut u32,
) {
    *count += 1;
    let id = *count;
    let random = |salt: u32| jitter(id, habit.salt.wrapping_add(salt));
    // The first step coarser keeps every fork and loses only sides; the
    // next loses the last generation of twigs.
    let deepest = habit.depth.saturating_sub(COARSER.get().saturating_sub(1));
    let forks = level < deepest && random(1) < habit.fork_chance;
    // A limb that stops forking early reaches as far as the generations it
    // stands for, a little short of the full sum so the crown stays round.
    let mut reach = length;
    if !forks {
        let mut child = length;
        for _ in level..habit.depth {
            child *= habit.shrink;
            reach += child * 0.8;
        }
    }
    let knots = if COARSER.get() >= 2 || level == habit.depth {
        2
    } else {
        3
    };
    let generations = (habit.depth + 1) as f32;
    // The colour of the growing tip: pale, and warmer or cooler by a shade.
    let shade = 0.88 + 0.12 * random(2);
    let tip = [
        shade,
        shade * (0.94 + 0.06 * random(3)),
        shade * (0.92 + 0.10 * random(4)),
    ];
    let mut path = Vec::with_capacity(knots);
    let mut at = start;
    let mut heading = dir;
    let wobble = Vec3::new(random(5) - 0.5, 0.0, random(6) - 0.5) * 0.25;
    let end_radius = radius
        * if forks {
            habit.taper
        } else {
            habit.taper * 0.8
        };
    for k in 0..knots {
        let f = k as f32 / (knots - 1) as f32;
        let age = ((level as f32 + f * reach / length) / generations).min(1.0);
        let pale = smooth(0.35, 1.0, age);
        let colour = [0, 1, 2].map(|c| foot[c] + (tip[c] - foot[c]) * pale);
        path.push(Knot {
            at,
            radius: radius + (end_radius - radius) * f,
            colour,
            aux: [0.0; 2],
        });
        heading = (heading + (Vec3::Y * habit.rise + wobble) / (knots - 1) as f32).normalize();
        at += heading * reach / (knots - 1) as f32;
    }
    let sides = if level == 0 {
        habit.sides
    } else {
        habit.twig_sides
    };
    m.append(tube(&path, sides, 3));
    if !forks {
        return;
    }
    let end = path[knots - 1].at;
    let out = (path[knots - 1].at - path[knots - 2].at).normalize();
    let side = out.cross(Vec3::Y).normalize_or(Vec3::X);
    for c in 0..habit.forks {
        // Children turn away from their parent's line about axes spaced
        // round it, the first set toward the outside of the colony.
        let round = c as f32 / habit.forks as f32 * TAU + random(7 + c as u32) * 0.8;
        let axis = glam::Quat::from_axis_angle(out, round) * side;
        let bend = habit.fork_angle * (0.75 + 0.5 * random(11 + c as u32));
        let child = glam::Quat::from_axis_angle(axis, bend) * out;
        grow(
            m,
            habit,
            end - out * end_radius * 0.6,
            child,
            length * habit.shrink * (0.85 + 0.3 * random(15 + c as u32)),
            end_radius * 0.9,
            level + 1,
            foot,
            count,
        );
    }
}

/// A coral colony of `habit` on a low, lumpy crust of its own dead skeleton,
/// which the shader beds into the sand.
fn colony(habit: &Habit, foot: [f32; 3], crust: [f32; 3]) -> Mesh {
    let salt = habit.salt;
    let mut m = sphere_with(
        1,
        move |p| 1.0 + 0.18 * (p[0] * 6.0 + salt as f32).sin() * (p[2] * 5.0).cos(),
        move |_| crust,
    )
    .scaled([0.12, 0.04, 0.11]);
    let mut count = 0;
    for k in 0..habit.trunks {
        let a = k as f32 / habit.trunks as f32 * TAU + jitter(k as u32, salt) * 0.9;
        let lean = habit.spread * (0.6 + 0.6 * jitter(k as u32, salt + 1));
        // The central trunks stand straighter.
        let lean = if k == 0 { lean * 0.3 } else { lean };
        let dir = Vec3::new(a.cos() * lean.sin(), lean.cos(), a.sin() * lean.sin());
        let from = Vec3::new(a.cos() * 0.04, 0.0, a.sin() * 0.04);
        let length = habit.length * (0.8 + 0.4 * jitter(k as u32, salt + 2));
        grow(
            &mut m,
            habit,
            from,
            dir,
            length,
            habit.radius,
            0,
            foot,
            &mut count,
        );
    }
    let top = m.vertices.iter().map(|v| v.pos[1]).fold(0.1, f32::max);
    m.with_aux(move |p| [0.0, (p[1] / top).clamp(0.0, 1.0)])
}

/// A branching reef coral, staghorn-like: a handful of trunks leaning out
/// of a low crust and forking twice into tapering, upturned antlers, pale at
/// every tip. About half a unit tall and as wide.
fn coral() -> Mesh {
    colony(
        &Habit {
            trunks: 5,
            depth: 2,
            forks: 2,
            fork_chance: 0.9,
            length: 0.20,
            shrink: 0.74,
            radius: 0.046,
            taper: 0.78,
            spread: 0.85,
            fork_angle: 0.60,
            rise: 0.16,
            sides: 6,
            twig_sides: 5,
            salt: 17,
        },
        [0.62, 0.55, 0.52],
        [0.55, 0.52, 0.48],
    )
}

/// A bushy coral, like cauliflower or bird's-nest coral: many short, stubby
/// branches packed into a rounded head, each forking into three blunt
/// twigs. Lower and denser than [`coral`], so a thicket of both reads as
/// more than one species.
fn coral_bush() -> Mesh {
    colony(
        &Habit {
            trunks: 7,
            depth: 1,
            forks: 3,
            fork_chance: 0.9,
            length: 0.16,
            shrink: 0.75,
            radius: 0.050,
            taper: 0.85,
            spread: 0.85,
            fork_angle: 0.50,
            rise: 0.35,
            sides: 5,
            twig_sides: 4,
            salt: 41,
        },
        [0.66, 0.58, 0.55],
        [0.58, 0.55, 0.50],
    )
}

fn smooth(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A table coral: a plate of acropora spread flat on a short stout stem,
/// its rim lobed, wavy and pale with new growth, its underside in shade and
/// ribbed with the radial branches it grew from. One unit across and about
/// two thirds of a unit tall.
fn coral_table() -> Mesh {
    // Cupped: the plate rises to its rim, so it is never a bare line
    // seen edge on.
    let profile = [
        (0.0, 0.0),
        (0.18, 0.0),
        (0.11, 0.20),
        (0.12, 0.38),
        (0.30, 0.47),
        (0.62, 0.53),
        (1.0, 0.66),
        (0.97, 0.72),
        (0.62, 0.62),
        (0.28, 0.56),
        (0.0, 0.54),
    ];
    lathe(
        &profile,
        28,
        |y, a| {
            // Lobes of every size, so the outline is no regular polygon.
            let wave = 0.10 * (a * 3.0 + 0.7).sin()
                + 0.07 * (a * 7.0 + 1.3).sin()
                + 0.035 * (a * 13.0 + 2.1).sin();
            1.0 + wave * smooth(0.3, 0.6, y)
        },
        |y, a| {
            let rim = smooth(0.62, 0.69, y) * (1.0 - smooth(0.70, 0.73, y));
            let ribs = 0.5 + 0.5 * (a * 31.0).sin();
            let v = 0.72 + 0.10 * ribs;
            let under = if y < 0.55 { 0.66 + 0.14 * ribs } else { 1.0 };
            let stem = 1.0 - smooth(0.25, 0.45, y);
            let top = [v * under, v * under * 0.95, v * under * 0.90];
            let top = [0, 1, 2].map(|c| top[c] * (1.0 - 0.25 * stem));
            [0, 1, 2].map(|c| top[c] + (1.0 - top[c]) * rim * 0.8)
        },
        |_| [0.0; 2],
    )
}

/// Finger coral: a clump of upright, blunt fingers, some forked once, out of
/// one low crust. Coarser, the forks and then a few fingers go.
fn coral_finger() -> Mesh {
    colony(
        &Habit {
            trunks: if COARSER.get() >= 2 { 6 } else { 9 },
            depth: 1,
            forks: 2,
            fork_chance: 0.35,
            length: 0.30,
            shrink: 0.55,
            radius: 0.048,
            taper: 0.92,
            spread: 0.38,
            fork_angle: 0.38,
            rise: 0.45,
            sides: 6,
            twig_sides: 5,
            salt: 63,
        },
        [0.70, 0.64, 0.60],
        [0.60, 0.56, 0.52],
    )
}

/// A brain coral: a low, lumpy boulder dome on a flat foot, a unit across
/// and three quarters of one tall. Its meandering
/// ridges and grooves are the [`Surface::Brain`] texture's, which the model
/// carries; the mesh adds the boulder's own swell and a shaded skirt.
fn coral_brain() -> Mesh {
    let mut m = sphere_with(
        3,
        |p| {
            1.0 + 0.07 * (p[0] * 4.0 + 1.0).sin() * (p[2] * 3.0).cos()
                + 0.04 * (p[1] * 5.0 + p[0] * 2.0).sin()
        },
        |p| {
            // In shade toward its foot.
            let v = 0.70 + 0.30 * smooth(-0.6, 0.5, p[1]);
            [v, v * 0.97, v * 0.94]
        },
    );
    // Flattened underneath, where it sits on the reef.
    for v in &mut m.vertices {
        if v.pos[1] < 0.0 {
            v.pos[1] *= 0.2;
        }
        v.pos[1] = v.pos[1] * 0.65 + 0.1;
        v.aux = [0.0, 0.0];
    }
    m.smooth()
}

/// A sea anemone: a short column under a disc, ringed by tentacles that curl
/// out and up, pale and bright at their tips. The tentacles carry `aux.y`
/// from root to tip, so the sway waves them and leaves the column still.
/// Coarser, the inner ring goes and then half the outer.
fn anemone() -> Mesh {
    let coarse = COARSER.get();
    let mut m = lathe(
        &[
            (0.0, 0.0),
            (0.13, 0.0),
            (0.11, 0.10),
            (0.13, 0.18),
            (0.17, 0.22),
            (0.0, 0.23),
        ],
        10,
        |_, _| 1.0,
        |y, _| {
            let v = 0.55 + 0.25 * smooth(0.0, 0.2, y);
            [v, v * 0.92, v * 0.9]
        },
        |_| [0.0; 2],
    );
    let rings: &[(usize, f32, f32, f32)] = match coarse {
        0 => &[(16, 0.15, 0.30, 0.95), (9, 0.08, 0.24, 0.35)],
        1 => &[(14, 0.15, 0.30, 0.90)],
        _ => &[(9, 0.15, 0.30, 0.90)],
    };
    for (r, &(count, from, length, lean)) in rings.iter().enumerate() {
        for k in 0..count {
            let i = (r * 32 + k) as u32;
            let a = (k as f32 + 0.5 * r as f32) / count as f32 * TAU + 0.2 * jitter(i, 5);
            let out = Vec3::new(a.cos(), 0.0, a.sin());
            let length = length * (0.8 + 0.4 * jitter(i, 6));
            let root = out * from + Vec3::Y * 0.22;
            // Out over the rim, then curling back up.
            let mid = root + (out * lean.sin() + Vec3::Y * lean.cos()) * length * 0.5;
            let end = mid + (out * 0.45 + Vec3::Y).normalize() * length * 0.5;
            let knots: Vec<Knot> = if coarse >= 2 {
                vec![(root, 0.0), (end, 1.0)]
            } else {
                vec![(root, 0.0), (mid, 0.5), (end, 1.0)]
            }
            .into_iter()
            .map(|(at, f)| {
                let pale = smooth(0.3, 1.0, f);
                let tip = 0.9 + 0.1 * jitter(i, 7);
                Knot {
                    at,
                    radius: 0.024 * (1.0 - 0.45 * f),
                    colour: [
                        0.78 + (tip - 0.78) * pale,
                        0.74 + (tip - 0.74) * pale,
                        0.74 + (tip - 0.74) * pale,
                    ],
                    aux: [0.0, 0.25 + 0.75 * f],
                }
            })
            .collect();
            m.append(tube(&knots, 4, 3));
        }
    }
    m
}

/// A clump of sea whips: long, thin gorgonian rods rising from one holdfast,
/// each gently curved and swaying from the top. Six of them, four coarser.
fn sea_whip() -> Mesh {
    let coarse = COARSER.get();
    let mut m = sphere_with(0, |_| 1.0, |_| [0.55, 0.50, 0.48]).scaled([0.05, 0.03, 0.05]);
    let whips = if coarse >= 2 { 4 } else { 6 };
    let knots = if coarse >= 1 { 3 } else { 5 };
    for k in 0..whips {
        let i = k as u32;
        let a = k as f32 / whips as f32 * TAU + jitter(i, 21);
        let lean = 0.10 + 0.30 * jitter(i, 22);
        let height = 0.65 + 0.35 * jitter(i, 23);
        let out = Vec3::new(a.cos(), 0.0, a.sin());
        let path: Vec<Knot> = (0..knots)
            .map(|j| {
                let f = j as f32 / (knots - 1) as f32;
                // Leaning out more toward the top, in a soft curve.
                let at = out * (0.02 + lean * f * f * height) + Vec3::Y * height * f;
                let v = 0.72 + 0.28 * smooth(0.2, 1.0, f);
                Knot {
                    at,
                    radius: 0.016 * (1.0 - 0.5 * f),
                    colour: [v, v * 0.96, v * 0.94],
                    aux: [0.0, f],
                }
            })
            .collect();
        m.append(tube(&path, 4, 3));
    }
    m
}

/// A clump of sargassum weed: a flattened, lobed raft of fronds with tendrils
/// trailing below it. It floats just under the surface, so its underside is
/// the side the window sees.
fn sargassum() -> Mesh {
    let weed = [0.72, 0.62, 0.28];
    let pale = [0.90, 0.82, 0.52];
    let mut m = sphere_with(
        2,
        |p| {
            let lobe = 1.0 + 0.22 * ((p[0] * 7.3).sin() * (p[2] * 6.1).cos());
            let underside = if p[1] < -0.1 { 0.75 } else { 1.0 };
            lobe * underside
        },
        |p| {
            if p[1] < -0.2 {
                [0.42, 0.36, 0.16]
            } else {
                [0.72, 0.62, 0.28]
            }
        },
    )
    .scaled([0.72, 0.16, 0.58]);
    for k in 0..10 {
        let a = k as f32 / 10.0 * TAU;
        let r = 0.12 + 0.34 * (k as f32 * 2.7).sin().mul_add(0.5, 0.5);
        let root = [a.cos() * r, -0.01, a.sin() * r];
        let len = 0.15 + 0.30 * (k as f32 * 1.3).cos().mul_add(0.5, 0.5);
        let mid = [
            root[0] + 0.05 * (a * 3.0).sin(),
            -len * 0.5,
            root[2] + 0.05 * (a * 2.0).cos(),
        ];
        let tip = [
            root[0] + 0.10 * (a * 2.0).sin(),
            -len,
            root[2] + 0.10 * (a * 3.0).cos(),
        ];
        m.append(rod(root, mid, 0.012, 0.008, weed));
        m.append(rod(mid, tip, 0.008, 0.002, pale));
    }
    m.with_aux(|_p| [0.0, 0.5])
}

/// A jellyfish's four frilled oral arms in one model, hanging from the mouth
/// under the bell in the bell's own frame, so one instance placed like the
/// bell carries all four and the shader bends them with it. Each arm is a
/// ribbon turned edge-on to the bell's axis, tapering and twisting as it
/// falls, its two edges ruffled into frills that the middle of the ribbon
/// does not share. `aux.x` runs from the root (0) to the tip (1): the
/// trailing wave (`animate`, kind 10) grows and lags down it.
fn jelly_arm() -> Mesh {
    let segments = fewer(14, 5);
    let across = 3;
    let mut m = Mesh::default();
    for k in 0..4u32 {
        let ang = (k as f32 + 0.5) / 4.0 * TAU;
        let (out, side) = ([ang.cos(), 0.0, ang.sin()], [-ang.sin(), 0.0, ang.cos()]);
        let len = 1.05 + 0.30 * jitter(k, 41);
        let mut rows = Vec::with_capacity(segments + 1);
        for i in 0..=segments {
            let t = i as f32 / segments as f32;
            // The arm's spine leaves the mouth and leans out a little.
            let r = 0.07 + 0.16 * t;
            let centre = [out[0] * r, 0.10 - t * len, out[2] * r];
            let w = 0.21 * (1.0 - 0.70 * t) * (0.80 + 0.20 * (t * 9.0 + k as f32).sin());
            // A slow twist down the arm: the ribbon's breadth turns from
            // the radial plane toward the tangent.
            let twist = t * 1.6 + k as f32 * 0.4;
            let (c, sn) = (twist.cos(), twist.sin());
            let breadth = [out[0] * c + side[0] * sn, 0.0, out[2] * c + side[2] * sn];
            let normal = [-out[0] * sn + side[0] * c, 0.0, -out[2] * sn + side[2] * c];
            let mut row = Vec::with_capacity(across + 1);
            for j in 0..=across {
                let u = j as f32 / across as f32 * 2.0 - 1.0;
                // The frill: the edges ruffle out of the ribbon's plane,
                // ever tighter toward the tip.
                let frill = 0.085
                    * (t * (20.0 + 6.0 * t) + u * 1.7 + k as f32).sin()
                    * u.abs().powf(1.5)
                    * (0.5 + t);
                let x = u * w;
                let pos = [
                    centre[0] + breadth[0] * x + normal[0] * frill,
                    centre[1] + 0.02 * u.abs() * (t * 13.0).sin(),
                    centre[2] + breadth[2] * x + normal[2] * frill,
                ];
                let pale = 1.0 - 0.18 * (1.0 - u.abs());
                row.push(m.vertex(pos, [pale, pale, 1.0], [t, 0.0]));
            }
            rows.push(row);
        }
        for i in 0..segments {
            for j in 0..across {
                m.quad(
                    rows[i][j],
                    rows[i][j + 1],
                    rows[i + 1][j + 1],
                    rows[i + 1][j],
                );
            }
        }
    }
    m.smooth()
}

/// A jellyfish's fringe of tentacles in one model: twelve fine threads
/// hanging from just inside the bell's margin, in the bell's frame, every
/// other one shorter. Placed like the bell with its height stretched to the
/// species' tentacle length, it costs one instance where a dozen tubes did,
/// and the shader can bend every thread from the bell's pulse: the margin
/// pulls the roots in and the stroke runs down them. Three-sided, which
/// reads as round at a thread's width. `aux.x` is how far down the longest
/// thread a vertex hangs, so the wave keeps step across long and short.
fn jelly_fringe() -> Mesh {
    const THREADS: u32 = 12;
    let segments = fewer(10, 3);
    let sides = 3;
    let mut m = Mesh::default();
    for k in 0..THREADS {
        let ang = (k as f32 + 0.5) / THREADS as f32 * TAU + 0.12 * (jitter(k, 43) - 0.5);
        let (cx, cz) = (ang.cos(), ang.sin());
        let len = if k % 2 == 0 {
            0.80 + 0.20 * jitter(k, 44)
        } else {
            0.45 + 0.25 * jitter(k, 45)
        };
        let mut rings = Vec::with_capacity(segments + 1);
        for i in 0..=segments {
            let t = i as f32 / segments as f32;
            let r = 0.94 + 0.10 * t;
            let y = 0.012 - t * len;
            let thick = 0.028 * (1.0 - 0.65 * t);
            let ring: Vec<u32> = (0..sides)
                .map(|s| {
                    let a = s as f32 / sides as f32 * TAU + ang;
                    // The cross-section in the thread's own horizontal frame.
                    let (dx, dz) = (a.cos() * thick, a.sin() * thick);
                    m.vertex([cx * r + dx, y, cz * r + dz], [1.0; 3], [t * len, 0.0])
                })
                .collect();
            rings.push(ring);
        }
        for w in rings.windows(2) {
            for s in 0..sides {
                let n = (s + 1) % sides;
                m.quad(w[0][s], w[1][s], w[1][n], w[0][n]);
            }
        }
    }
    m.smooth()
}

/// A comb jelly: a small ctenophore, an egg of clear jelly ribbed by eight
/// comb rows from pole to pole, along which `fs_glass` runs the cilia's
/// travelling rainbow. No bell and no pulse: it glides (`animate`, kind 11).
/// `aux.y` runs from the lower pole (0) to the upper (1).
fn comb() -> Mesh {
    let profile = [
        (0.00, 0.00),
        (0.30, 0.05),
        (0.50, 0.18),
        (0.60, 0.36),
        (0.62, 0.55),
        (0.56, 0.74),
        (0.42, 0.89),
        (0.22, 0.98),
        (0.00, 1.00),
    ];
    lathe_down_to(
        &profile,
        16,
        6,
        // The eight comb rows stand a little proud of the body.
        |y, a| 1.0 + 0.07 * (a * 8.0).cos().max(0.0).powi(4) * (y * PI).sin(),
        |y, _| [1.0, 0.94 + 0.06 * y, 1.0],
        |y| [0.0, y],
    )
}

/// A craggy hydrothermal chimney, hollow at the mouth. The outside climbs
/// in ledges and the lip flares before the wall turns back down into the
/// throat; mineral bands are baked into the vertex colour.
fn vent() -> Mesh {
    let profile = [
        (0.42, 0.00),
        (0.34, 0.10),
        (0.38, 0.22),
        (0.29, 0.36),
        (0.34, 0.50),
        (0.24, 0.64),
        (0.29, 0.78),
        (0.40, 0.89),
        (0.43, 0.97),
        (0.31, 1.00),
        (0.22, 0.96),
        (0.17, 0.89),
        (0.00, 0.86),
    ];
    lathe(
        &profile,
        20,
        |y, a| 1.0 + 0.10 * (a * 7.0 + y * 9.0).sin() + 0.05 * (a * 3.0 - y * 17.0).sin(),
        |y, a| {
            let band = 0.5 + 0.5 * (y * 19.0 + a * 2.0).sin();
            // Pale mineral crust gathers on the lip; the throat below it is
            // soot-black.
            let lip = ((y - 0.84) / 0.16).clamp(0.0, 1.0);
            [
                0.10 + 0.10 * band + 0.20 * lip,
                0.085 + 0.08 * band + 0.17 * lip,
                0.075 + 0.06 * band + 0.11 * lip,
            ]
        },
        |y| [0.0, y],
    )
}

/// Atlantis' far volcano, a unit across at its foot and a unit tall. The
/// flanks are concave, steepening toward the summit as a stratovolcano's
/// do, and narrow without ever flaring out again: the rim is the narrowest
/// the cone gets, and the crater sinks inside it. Gullies run down the
/// flanks, and the rock darkens from ash-grey at the foot to black, with a
/// glowing crust round the crater's lip.
fn volcano() -> Mesh {
    let profile = [
        (0.50, 0.00),
        (0.42, 0.06),
        (0.33, 0.16),
        (0.25, 0.30),
        (0.18, 0.48),
        (0.13, 0.66),
        (0.10, 0.82),
        (0.085, 0.94),
        (0.08, 1.00),
        (0.06, 0.97),
        (0.04, 0.90),
        (0.00, 0.88),
    ];
    lathe(
        &profile,
        28,
        |y, a| {
            // Gullies and spurs down the flanks, fading toward the rim so the
            // crater stays round, and a notch in the rim where lava spills.
            let gully = 0.10 * (a * 9.0 + y * 3.0).sin() + 0.05 * (a * 17.0 - y * 7.0).sin();
            let notch = -0.12 * smooth(0.85, 1.0, y) * smooth(0.6, 1.0, a.cos());
            1.0 + gully * (1.0 - 0.7 * y) + notch
        },
        |y, a| {
            let band = 0.5 + 0.5 * (y * 23.0 + a * 3.0).sin();
            let lip = smooth(0.90, 1.0, y);
            let ash = 1.0 - y;
            [
                0.11 + 0.05 * band + 0.06 * ash + 0.55 * lip,
                0.10 + 0.04 * band + 0.06 * ash + 0.18 * lip,
                0.095 + 0.035 * band + 0.06 * ash + 0.05 * lip,
            ]
        },
        |y| [0.0, y],
    )
}

/// A forest tree: a leaning trunk, six forking branches and a clustered
/// canopy. One instance per tree keeps the forest cheap while giving it a
/// silhouette with depth rather than a post with a ball on top.
fn tree() -> Mesh {
    let bark = [0.30, 0.20, 0.14];
    let leaf = [0.78, 0.82, 0.58];
    let mut m = Mesh::default();
    let base = [0.0, -0.04, 0.0];
    let middle = [0.035, 0.50, 0.015];
    let top = [-0.015, 0.97, 0.0];
    m.append(rod(base, middle, 0.105, 0.062, bark));
    m.append(rod(middle, top, 0.062, 0.020, bark));
    // Far off, a tree is a trunk, its boughs and a crown of a few clumps:
    // no buttresses, no forked twigs.
    let far = COARSER.get() >= 2;
    // A few buttresses, so the trunk grows out of the silt.
    for k in 0..if far { 0 } else { 3 } {
        let a = k as f32 * TAU / 3.0 + 0.5;
        m.append(rod(
            [a.cos() * 0.12, 0.0, a.sin() * 0.12],
            [a.cos() * 0.04, 0.22, a.sin() * 0.04],
            0.045,
            0.020,
            bark,
        ));
    }
    let mut leaf_clumps: Vec<([f32; 3], f32)> = Vec::new();
    for b in 0..6 {
        let angle = b as f32 / 6.0 * TAU + 0.35;
        let y = 0.30 + 0.085 * b as f32;
        let reach = 0.20 + 0.07 * (b as f32 * 1.7).sin().abs();
        let rise = 0.10 + 0.05 * (b as f32 * 2.3).cos().abs();
        let root = [middle[0] * (y / 0.5), y, middle[2] * (y / 0.5)];
        let tip = [
            root[0] + angle.cos() * reach,
            y + rise,
            root[2] + angle.sin() * reach,
        ];
        m.append(rod(root, tip, 0.032, 0.010, bark));
        leaf_clumps.push((tip, 0.10 + 0.025 * (b as f32 * 0.9).sin().abs()));
        if far {
            continue;
        }
        let fork = [
            tip[0] + (angle + 0.6).cos() * 0.11,
            tip[1] + 0.08,
            tip[2] + (angle + 0.6).sin() * 0.11,
        ];
        m.append(rod(tip, fork, 0.014, 0.005, bark));
        leaf_clumps.push((fork, 0.085));
    }
    // The crown: a broad, uneven collection of small clumps.
    let crown = if far { 3 } else { 5 };
    for k in 0..crown {
        let a = k as f32 / crown as f32 * TAU;
        let p = [
            top[0] + a.cos() * (0.10 + 0.04 * k as f32),
            top[1] - 0.02 + 0.04 * (k as f32 * 1.3).sin(),
            top[2] + a.sin() * (0.10 + 0.04 * k as f32),
        ];
        // Fewer clumps, each a little larger, so the crown keeps its bulk.
        leaf_clumps.push((p, if far { 0.13 } else { 0.105 }));
    }
    // Each clump is a spray of fronds: lance-shaped blades fanning up and
    // out from the twig's end and drooping at their tips, no two alike in
    // length, angle or shade.
    let fronds = if far { 3 } else { 5 };
    for (n, (centre, size)) in leaf_clumps.into_iter().enumerate() {
        let mut clump = Mesh::default();
        for k in 0..fronds {
            let r = |i: u32| jitter((n * 16 + k) as u32, 2600 + i);
            let a = k as f32 / fronds as f32 * TAU + 0.8 * r(0);
            let long = size * (1.5 + 0.7 * r(1));
            let wide = size * (0.42 + 0.2 * r(2));
            let up = 0.35 + 0.6 * r(3);
            let shade = 0.95 + 0.3 * r(4);
            let tone = [
                leaf[0] * shade,
                leaf[1] * shade,
                leaf[2] * (0.9 + 0.25 * r(5)),
            ];
            let (sa, ca) = a.sin_cos();
            // A bent diamond with a raised midrib above and below: closed,
            // so the tree stays sealed and its back faces (the trunks'
            // too) are culled, in eight triangles.
            let at = |t: f32| {
                let out = long * t * up.cos();
                // Rising, then bowing over at the tip.
                let rise = long * t * up.sin() - 0.35 * long * t * t;
                Vec3::new(centre[0] + ca * out, centre[1] + rise, centre[2] + sa * out)
            };
            let (base, mid, tip) = (at(0.0), at(0.45), at(1.0));
            let side = Vec3::new(-sa, 0.0, ca) * wide;
            let rib = side.cross(tip - base).normalize_or(Vec3::Y) * 0.12 * wide;
            let (left, right, top, under) = (mid - side, mid + side, mid + rib, mid - rib);
            // The top fan wound one way and the underside the other, so
            // every edge pairs; flipped whole if the top faces down.
            let fan = [
                (base, left, top),
                (base, top, right),
                (left, tip, top),
                (top, tip, right),
            ];
            let upward = (left - base).cross(top - base).dot(rib) > 0.0;
            for (a, b, c) in fan {
                let (b, c) = if upward { (b, c) } else { (c, b) };
                clump.facet_tri([a, b, c].map(|v| v.to_array()), [tone; 3], [0.0, 0.0]);
                let [a, b, c] = [a, b, c].map(|v| if v == top { under } else { v });
                let dim = tone.map(|v| v * 0.8);
                clump.facet_tri([a, c, b].map(|v| v.to_array()), [dim; 3], [0.0, 0.0]);
            }
        }
        m.append(clump);
    }
    m.with_aux(|p| [0.0, p[1].clamp(0.0, 1.0)])
}

/// What each part of a drowned-city model is, carried in `aux.x` to
/// `city_light` in `scene.wesl`: the city's material (`world::material::CITY`)
/// lights windows, panes and neon by it.
pub mod city {
    pub const PLAIN: f32 = 0.0;
    pub const WINDOWS: f32 = 1.0;
    pub const PANES: f32 = 2.0;
    pub const NEON: f32 = 3.0;
    /// How many kinds there are.
    pub const PARTS: usize = 4;
}

/// Add `part` to `m`, turned to face outward and marked as `kind` of city
/// surface. Every part of a city model is closed, and wound counter-clockwise
/// seen from outside with its normals pointing out, so the whole model is
/// sealed and its back faces culled however its parts were built or mirrored.
fn city_part(m: &mut Mesh, mut part: Mesh, kind: f32) {
    let pos = |v: &Vertex| Vec3::from_array(v.pos);
    let mut volume = 0.0f32;
    for t in part.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| pos(&part.vertices[i as usize]));
        volume += a.dot(b.cross(c));
    }
    if volume < 0.0 {
        for t in part.indices.as_chunks_mut::<3>().0 {
            t.swap(1, 2);
        }
    }
    // Normals that were worked out from the old winding point in; turn
    // each to agree with the faces about it.
    let mut faces = vec![Vec3::ZERO; part.vertices.len()];
    for t in part.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| pos(&part.vertices[i as usize]));
        let n = (b - a).cross(c - a);
        for &i in t {
            faces[i as usize] += n;
        }
    }
    for (v, f) in part.vertices.iter_mut().zip(faces) {
        if f.dot(Vec3::from_array(v.normal)) < 0.0 {
            v.normal = v.normal.map(|c| -c);
        }
        v.aux = [kind, polish(v.colour)];
    }
    m.append(part);
}

/// How much a city part of `colour` shines like polished brass, in `aux.y`
/// for `city_light`: by how much warmer than blue it is, so the brass of
/// the cornices, piers and fins shines fully, the bronzed iron a little and
/// the crusted footings, verdigris, glass and neon not at all.
fn polish(colour: [f32; 3]) -> f32 {
    let warmth = (colour[0] - colour[2]) / colour[0].max(1e-3);
    ((warmth - 0.2) / 0.3).clamp(0.0, 1.0)
}

/// `m` moved by `d`.
fn moved(m: Mesh, d: [f32; 3]) -> Mesh {
    m.map(move |p| [p[0] + d[0], p[1] + d[1], p[2] + d[2]], |n| n)
}

/// `m` turned by `angle` about y.
fn turned(m: Mesh, angle: f32) -> Mesh {
    let (s, c) = angle.sin_cos();
    let spin = move |p: [f32; 3]| [c * p[0] - s * p[2], p[1], s * p[0] + c * p[2]];
    m.map(spin, spin)
}

/// `m` laid along x: its y axis turned to x. A mirror, which `city_part`
/// winds back out.
fn along_x(m: Mesh) -> Mesh {
    m.map(|p| [p[1], p[0], p[2]], |n| [n[1], n[0], n[2]])
}

/// An upright cylinder of radius `r` from `y0` to `y1`, with flat ends and
/// hard edges round them: `segments` round, coarsening to `least`.
fn drum(r: f32, y0: f32, y1: f32, segments: usize, least: usize, colour: [f32; 3]) -> Mesh {
    let n = fewer(segments, least);
    let mut m = Mesh::default();
    let round = |s: usize| {
        let a = s as f32 / n as f32 * TAU;
        (a.cos(), a.sin())
    };
    let push = |m: &mut Mesh, pos: [f32; 3], normal: [f32; 3]| {
        m.vertices.push(Vertex {
            pos,
            normal,
            colour,
            aux: [0.0; 2],
        });
        m.vertices.len() as u32 - 1
    };
    let side: Vec<(u32, u32)> = (0..n)
        .map(|s| {
            let (c, sn) = round(s);
            let normal = [c, 0.0, sn];
            (
                push(&mut m, [r * c, y0, r * sn], normal),
                push(&mut m, [r * c, y1, r * sn], normal),
            )
        })
        .collect();
    for s in 0..n {
        let t = (s + 1) % n;
        m.quad(side[s].0, side[s].1, side[t].1, side[t].0);
    }
    for (y, up) in [(y0, -1.0), (y1, 1.0)] {
        let centre = push(&mut m, [0.0, y, 0.0], [0.0, up, 0.0]);
        let rim: Vec<u32> = (0..n)
            .map(|s| {
                let (c, sn) = round(s);
                push(&mut m, [r * c, y, r * sn], [0.0, up, 0.0])
            })
            .collect();
        for s in 0..n {
            let t = (s + 1) % n;
            if up > 0.0 {
                m.tri(centre, rim[t], rim[s]);
            } else {
                m.tri(centre, rim[s], rim[t]);
            }
        }
    }
    m
}

/// A ring of tube: a torus about y of radius `big`, its tube `small` thick.
fn ring(big: f32, small: f32, segments: usize, colour: [f32; 3]) -> Mesh {
    let around = fewer(6, 4);
    let profile: Vec<(f32, f32)> = (0..=around)
        .map(|k| {
            let a = k as f32 / around as f32 * TAU;
            (big + small * a.cos(), small * a.sin())
        })
        .collect();
    lathe_down_to(
        &profile,
        segments,
        6,
        |_, _| 1.0,
        move |_, _| colour,
        |_| [0.0; 2],
    )
}

/// A pointed cap about y: a cone of radius `r` at its foot and `h` tall.
fn point(r: f32, h: f32, segments: usize, least: usize, colour: [f32; 3]) -> Mesh {
    lathe_down_to(
        &[(0.0, 0.0), (r, 0.0), (0.0, h)],
        segments,
        least,
        |_, _| 1.0,
        move |_, _| colour,
        |_| [0.0; 2],
    )
}

/// A dome about y, `r` across and `h` tall, closed underneath.
fn cupola(r: f32, h: f32, segments: usize, least: usize, colour: [f32; 3]) -> Mesh {
    let steps = fewer(8, 3);
    let mut profile = vec![(0.0, 0.0)];
    profile.extend((0..=steps).map(|k| {
        let a = k as f32 / steps as f32 * PI * 0.5;
        (r * a.cos(), h * a.sin())
    }));
    lathe_down_to(
        &profile,
        segments,
        least,
        |_, _| 1.0,
        move |_, _| colour,
        |_| [0.0; 2],
    )
}

/// A beacon: a small sphere of neon, `r` across, at `at`.
fn beacon(m: &mut Mesh, r: f32, at: [f32; 3]) {
    let ball = sphere_with(1, |_| 1.0, |_| WHITE).scaled([r; 3]);
    city_part(m, moved(ball, at), city::NEON);
}

/// Brass and iron, as the city's models are built of: bronzed iron walls,
/// brass cornices and piers, verdigris pipes and barnacled footings, and lit
/// glass. The instance's colour tints them all; neon is white here and takes
/// its colour from the instance.
const IRON: [f32; 3] = [0.44, 0.39, 0.31];
const BRASS: [f32; 3] = [0.78, 0.60, 0.32];
const PIER: [f32; 3] = [0.58, 0.46, 0.28];
const VERDIGRIS: [f32; 3] = [0.34, 0.50, 0.40];
const CRUST: [f32; 3] = [0.34, 0.38, 0.29];
const BARNACLE: [f32; 3] = [0.62, 0.60, 0.52];
const GLASS: [f32; 3] = [0.55, 0.70, 0.62];
const WHITE: [f32; 3] = [1.0; 3];

/// The barnacle clumps round a footing of half-width `r`, square or
/// `round`; only at full detail, as they are too small to miss further off.
fn barnacles(m: &mut Mesh, r: f32, round: bool) {
    if COARSER.get() > 0 {
        return;
    }
    for k in 0..8 {
        let a = k as f32 / 8.0 * TAU + 0.3;
        let reach = if round {
            r
        } else {
            r / a.cos().abs().max(a.sin().abs())
        };
        let size = 0.05 + 0.025 * ((k * 5) % 3) as f32;
        let clump = sphere_with(0, |_| 1.0, |_| BARNACLE).scaled([size, size * 0.7, size]);
        city_part(
            m,
            moved(
                clump,
                [
                    a.cos() * reach,
                    0.10 + 0.04 * (k % 2) as f32,
                    a.sin() * reach,
                ],
            ),
            city::PLAIN,
        );
    }
}

/// The drowned city's square tower, about four and three quarter units tall
/// at unit scale: three tiers of windowed wall, each stepped back behind a
/// brass cornice, ribbed with piers that rise past it into pinnacles; neon up
/// the middle tier's corners and round the crown; a stepped crown, a spire
/// and a beacon. Pipes climb its first tier and barnacles crust its foot. The
/// piers thin out at each coarser level, which is most of what it loses.
fn tower() -> Mesh {
    let mut m = Mesh::default();
    city_part(
        &mut m,
        block([0.64, 0.25, 0.64], [0.0, -0.13, 0.0], CRUST),
        city::PLAIN,
    );
    city_part(
        &mut m,
        block([0.515, 0.17, 0.515], [0.0, 0.27, 0.0], CRUST),
        city::PLAIN,
    );
    barnacles(&mut m, 0.52, false);
    let tiers = [
        (0.50, 0.10, 2.20, 4),
        (0.38, 2.20, 3.20, 3),
        (0.26, 3.20, 3.80, 2),
    ];
    for (k, &(hw, y0, y1, piers)) in tiers.iter().enumerate() {
        let mid = (y0 + y1) * 0.5;
        let half = (y1 - y0) * 0.5;
        city_part(
            &mut m,
            block([hw, half, hw], [0.0, mid, 0.0], IRON),
            city::WINDOWS,
        );
        city_part(
            &mut m,
            block([hw + 0.03, 0.03, hw + 0.03], [0.0, y1, 0.0], BRASS),
            city::PLAIN,
        );
        // Piers down each face, between the columns of windows.
        let n = fewer(piers, 1);
        for i in 0..n {
            let u = if n == 1 {
                0.0
            } else {
                -0.72 * hw + i as f32 * 1.44 * hw / (n - 1) as f32
            };
            for face in 0..4 {
                let pier = block([0.02, half, 0.014], [hw + 0.012, mid, u], PIER);
                city_part(&mut m, turned(pier, face as f32 * PI * 0.5), city::PLAIN);
            }
        }
        // Corner piers, rising past the cornice into pinnacles; on the middle
        // tier they are neon.
        let (corner, colour) = if k == 1 {
            (city::NEON, WHITE)
        } else {
            (city::PLAIN, BRASS)
        };
        for (sx, sz) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
            city_part(
                &mut m,
                block(
                    [0.035, half + 0.06, 0.035],
                    [sx * hw, mid + 0.06, sz * hw],
                    colour,
                ),
                corner,
            );
        }
    }
    // Pipes up the first tier, either side of the middle pier.
    for z in [-0.27, 0.27] {
        city_part(
            &mut m,
            moved(drum(0.035, 0.10, 2.20, 8, 8, VERDIGRIS), [0.55, 0.0, z]),
            city::PLAIN,
        );
    }
    // The crown: a neon band, two brass steps, the spire and its beacon.
    city_part(
        &mut m,
        block([0.272, 0.022, 0.272], [0.0, 3.62, 0.0], WHITE),
        city::NEON,
    );
    city_part(
        &mut m,
        block([0.19, 0.06, 0.19], [0.0, 3.86, 0.0], BRASS),
        city::PLAIN,
    );
    city_part(
        &mut m,
        block([0.12, 0.06, 0.12], [0.0, 3.98, 0.0], BRASS),
        city::PLAIN,
    );
    city_part(
        &mut m,
        moved(point(0.06, 0.7, 8, 4, BRASS), [0.0, 4.04, 0.0]),
        city::PLAIN,
    );
    beacon(&mut m, 0.035, [0.0, 4.74, 0.0]);
    m
}

/// The drowned city's round tower: a ribbed drum of windows stepped back
/// once behind a brass cornice, a neon band round its upper drum, a lit
/// glass cupola and a needle with its beacon.
fn rotunda() -> Mesh {
    let mut m = Mesh::default();
    city_part(&mut m, drum(0.64, -0.38, 0.12, 20, 8, CRUST), city::PLAIN);
    city_part(&mut m, drum(0.475, 0.10, 0.42, 20, 8, CRUST), city::PLAIN);
    barnacles(&mut m, 0.48, true);
    for (r, y0, y1, ribs) in [(0.45, 0.10, 2.60, 12), (0.34, 2.60, 3.50, 8)] {
        city_part(&mut m, drum(r, y0, y1, 24, 8, IRON), city::WINDOWS);
        city_part(
            &mut m,
            drum(r + 0.05, y1 - 0.04, y1 + 0.04, 24, 8, BRASS),
            city::PLAIN,
        );
        let n = fewer(ribs, 4);
        for k in 0..n {
            let rib = block(
                [0.016, (y1 - y0) * 0.5, 0.02],
                [r + 0.008, (y0 + y1) * 0.5, 0.0],
                PIER,
            );
            city_part(
                &mut m,
                turned(rib, (k as f32 + 0.5) / n as f32 * TAU),
                city::PLAIN,
            );
        }
    }
    city_part(&mut m, drum(0.352, 3.26, 3.31, 24, 8, WHITE), city::NEON);
    for a in [0.8f32, -0.8] {
        city_part(
            &mut m,
            moved(
                drum(0.035, 0.10, 2.56, 8, 8, VERDIGRIS),
                [0.50 * a.cos(), 0.0, 0.50 * a.sin()],
            ),
            city::PLAIN,
        );
    }
    // The cupola: lit panes from the cornice up.
    city_part(
        &mut m,
        moved(cupola(0.30, 0.34, 20, 6, GLASS), [0.0, 3.54, 0.0]),
        city::PANES,
    );
    city_part(
        &mut m,
        moved(point(0.035, 0.75, 8, 4, BRASS), [0.0, 3.84, 0.0]),
        city::PLAIN,
    );
    beacon(&mut m, 0.03, [0.0, 4.58, 0.0]);
    m
}

/// A glass dome a unit across on a windowed drum, lit from within, with a
/// brass lantern and its beacon on top.
fn dome() -> Mesh {
    let mut m = Mesh::default();
    city_part(&mut m, drum(1.0, -0.35, 0.34, 28, 10, IRON), city::WINDOWS);
    city_part(&mut m, drum(1.04, 0.31, 0.38, 28, 10, BRASS), city::PLAIN);
    city_part(
        &mut m,
        moved(cupola(0.97, 0.80, 28, 8, GLASS), [0.0, 0.38, 0.0]),
        city::PANES,
    );
    city_part(&mut m, drum(0.12, 1.10, 1.30, 10, 5, BRASS), city::PLAIN);
    city_part(
        &mut m,
        moved(point(0.15, 0.2, 10, 5, BRASS), [0.0, 1.30, 0.0]),
        city::PLAIN,
    );
    beacon(&mut m, 0.04, [0.0, 1.54, 0.0]);
    m
}

/// A glass walkway: a tube of lit panes from y = 0 to 1, a unit in radius,
/// ringed with brass. Stretched between two towers by `world::between`.
fn walkway() -> Mesh {
    let mut m = Mesh::default();
    city_part(&mut m, drum(1.0, 0.0, 1.0, 14, 6, GLASS), city::PANES);
    let rings = fewer(8, 3);
    for k in 0..rings {
        let y = (k as f32 + 0.5) / rings as f32;
        city_part(
            &mut m,
            drum(1.14, y - 0.012, y + 0.012, 14, 6, BRASS),
            city::PLAIN,
        );
    }
    m
}

/// A run of the great pipes: one along x from -1 to 1, lying on two saddles
/// with its flanges, a riser with a cap, and a valve wheel on its stem.
fn pipework() -> Mesh {
    let mut m = Mesh::default();
    let r = 0.07;
    city_part(
        &mut m,
        moved(along_x(drum(r, -1.0, 1.0, 12, 6, VERDIGRIS)), [0.0, r, 0.0]),
        city::PLAIN,
    );
    for x in [-0.92, -0.35, 0.35, 0.92] {
        city_part(
            &mut m,
            moved(
                along_x(drum(r * 1.35, -0.025, 0.025, 12, 6, BRASS)),
                [x, r, 0.0],
            ),
            city::PLAIN,
        );
    }
    for x in [-0.62, 0.62] {
        city_part(
            &mut m,
            block([0.03, 0.04, 0.09], [x, 0.04, 0.0], IRON),
            city::PLAIN,
        );
    }
    city_part(
        &mut m,
        moved(drum(0.05, r, 0.75, 10, 5, VERDIGRIS), [0.62, 0.0, 0.0]),
        city::PLAIN,
    );
    city_part(
        &mut m,
        moved(drum(0.07, 0.72, 0.80, 10, 5, BRASS), [0.62, 0.0, 0.0]),
        city::PLAIN,
    );
    city_part(&mut m, drum(0.016, 0.12, 0.30, 6, 4, BRASS), city::PLAIN);
    city_part(
        &mut m,
        moved(ring(0.085, 0.012, 14, BRASS), [0.0, 0.30, 0.0]),
        city::PLAIN,
    );
    for a in [0.0, PI * 0.5] {
        city_part(
            &mut m,
            turned(block([0.085, 0.006, 0.006], [0.0, 0.30, 0.0], BRASS), a),
            city::PLAIN,
        );
    }
    m
}

/// A neon sign: a ring with a bar through it and a chevron under, on an
/// iron plate bracketed off a wall, facing +z.
fn sign() -> Mesh {
    let mut m = Mesh::default();
    city_part(
        &mut m,
        block([0.24, 0.30, 0.012], [0.0, 0.0, -0.02], [0.20, 0.18, 0.15]),
        city::PLAIN,
    );
    let roundel = ring(0.17, 0.014, 20, WHITE).map(|p| [p[0], p[2], p[1]], |n| [n[0], n[2], n[1]]);
    city_part(&mut m, roundel, city::NEON);
    city_part(
        &mut m,
        block([0.016, 0.27, 0.014], [0.0, 0.0, 0.0], WHITE),
        city::NEON,
    );
    for side in [-1.0f32, 1.0] {
        let (s, c) = (side * 0.5).sin_cos();
        let bar = block([0.07, 0.012, 0.012], [0.0, 0.0, 0.0], WHITE).map(
            move |p| {
                [
                    c * p[0] - s * p[1] + side * 0.06,
                    s * p[0] + c * p[1] - 0.20,
                    p[2],
                ]
            },
            move |n| [c * n[0] - s * n[1], s * n[0] + c * n[1], n[2]],
        );
        city_part(&mut m, bar, city::NEON);
        city_part(
            &mut m,
            block([0.02, 0.02, 0.04], [side * 0.18, 0.24, -0.06], IRON),
            city::PLAIN,
        );
    }
    m
}

/// The drowned city's stepped pyramid: four tiers of windowed wall, each set
/// back behind a brass cornice, with a neon band and corner piers on the
/// middle tiers, a stepped crown and a beacon. It fills a block with a lower,
/// broader silhouette than the towers and catches the eye from across the
/// avenue.
fn ziggurat() -> Mesh {
    let mut m = Mesh::default();
    city_part(
        &mut m,
        block([0.72, 0.05, 0.72], [0.0, -0.03, 0.0], CRUST),
        city::PLAIN,
    );
    barnacles(&mut m, 0.72, false);
    let tiers = [
        (0.66, 0.02, 0.60, 4),
        (0.53, 0.60, 1.16, 3),
        (0.40, 1.16, 1.68, 2),
        (0.27, 1.68, 2.16, 1),
        (0.15, 2.16, 2.52, 0),
    ];
    for (k, &(hw, y0, y1, piers)) in tiers.iter().enumerate() {
        let mid = (y0 + y1) * 0.5;
        let half = (y1 - y0) * 0.5;
        city_part(
            &mut m,
            block([hw, half, hw], [0.0, mid, 0.0], IRON),
            city::WINDOWS,
        );
        city_part(
            &mut m,
            block([hw + 0.028, 0.022, hw + 0.028], [0.0, y1, 0.0], BRASS),
            city::PLAIN,
        );
        // A neon string course on two tiers, and brass corner piers rising
        // past every cornice into small pinnacles.
        if k == 1 || k == 3 {
            city_part(
                &mut m,
                block(
                    [hw + 0.012, 0.010, hw + 0.012],
                    [0.0, y0 + 0.055, 0.0],
                    WHITE,
                ),
                city::NEON,
            );
        }
        let n = fewer(piers, 1);
        for i in 0..n {
            let u = if n == 1 {
                0.0
            } else {
                -0.72 * hw + i as f32 * 1.44 * hw / (n - 1) as f32
            };
            for face in 0..4 {
                let pier = block([0.018, half, 0.014], [hw + 0.012, mid, u], PIER);
                city_part(&mut m, turned(pier, face as f32 * PI * 0.5), city::PLAIN);
            }
        }
        let (corner, colour) = if k == 1 {
            (city::NEON, WHITE)
        } else {
            (city::PLAIN, BRASS)
        };
        for (sx, sz) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
            city_part(
                &mut m,
                block(
                    [0.024, half + 0.055, 0.024],
                    [sx * hw, mid + 0.055, sz * hw],
                    colour,
                ),
                corner,
            );
        }
    }
    city_part(
        &mut m,
        block([0.175, 0.05, 0.175], [0.0, 2.58, 0.0], BRASS),
        city::PLAIN,
    );
    city_part(
        &mut m,
        block([0.115, 0.035, 0.115], [0.0, 2.66, 0.0], BRASS),
        city::PLAIN,
    );
    city_part(
        &mut m,
        moved(point(0.055, 0.60, 8, 4, BRASS), [0.0, 2.69, 0.0]),
        city::PLAIN,
    );
    beacon(&mut m, 0.03, [0.0, 3.32, 0.0]);
    m
}

/// The drowned city's arcade: a low, broad hall of two windowed floors, a
/// colonnade along both long faces under a lit glass canopy, a neon marquee
/// over the doors and a small lit cupola on the roof. It is the street's
/// frontage, between the towers.
fn arcade() -> Mesh {
    let mut m = Mesh::default();
    city_part(
        &mut m,
        block([0.98, 0.05, 0.62], [0.0, -0.03, 0.0], CRUST),
        city::PLAIN,
    );
    barnacles(&mut m, 0.95, false);
    city_part(
        &mut m,
        block([0.92, 0.42, 0.56], [0.0, 0.48, 0.0], IRON),
        city::WINDOWS,
    );
    city_part(
        &mut m,
        block([0.96, 0.024, 0.60], [0.0, 0.92, 0.0], BRASS),
        city::PLAIN,
    );
    city_part(
        &mut m,
        block([0.74, 0.16, 0.42], [0.0, 1.10, 0.0], IRON),
        city::WINDOWS,
    );
    city_part(
        &mut m,
        block([0.78, 0.020, 0.46], [0.0, 1.28, 0.0], BRASS),
        city::PLAIN,
    );
    city_part(
        &mut m,
        block([0.66, 0.030, 0.36], [0.0, 1.31, 0.0], BRASS),
        city::PLAIN,
    );
    city_part(
        &mut m,
        moved(cupola(0.15, 0.13, 14, 5, GLASS), [0.0, 1.34, 0.0]),
        city::PANES,
    );
    city_part(&mut m, drum(0.035, 1.46, 1.52, 8, 4, BRASS), city::PLAIN);
    beacon(&mut m, 0.022, [0.0, 1.55, 0.0]);
    // The colonnade and its glass canopy, on both long faces.
    for side in [-1.0f32, 1.0] {
        let cols = fewer(5, 3);
        for k in 0..cols {
            let u = if cols == 1 {
                0.0
            } else {
                -0.70 + k as f32 * 1.40 / (cols - 1) as f32
            };
            city_part(
                &mut m,
                moved(drum(0.034, 0.06, 0.88, 8, 4, PIER), [u, 0.0, side * 0.585]),
                city::PLAIN,
            );
            city_part(
                &mut m,
                block([0.055, 0.020, 0.055], [u, 0.88, side * 0.585], BRASS),
                city::PLAIN,
            );
        }
        city_part(
            &mut m,
            block([0.82, 0.018, 0.19], [0.0, 0.79, side * 0.665], GLASS),
            city::PANES,
        );
        city_part(
            &mut m,
            block([0.82, 0.010, 0.022], [0.0, 0.772, side * 0.755], WHITE),
            city::NEON,
        );
        // A dark marquee board with a neon border over the canopy.
        city_part(
            &mut m,
            block([0.50, 0.10, 0.018], [0.0, 1.04, side * 0.575], [0.16; 3]),
            city::PLAIN,
        );
        city_part(
            &mut m,
            block([0.46, 0.008, 0.024], [0.0, 1.13, side * 0.580], WHITE),
            city::NEON,
        );
        for sx in [-1.0f32, 1.0] {
            city_part(
                &mut m,
                block(
                    [0.018, 0.36, 0.018],
                    [sx * 0.735, 0.49, side * 0.575],
                    WHITE,
                ),
                city::NEON,
            );
        }
    }
    m
}

/// The drowned city's works: a riveted hall with a sawtooth roof of lit
/// skylights, two banded smokestacks, a run of great pipes and a glowing
/// furnace door. It is the city's industry, lower and dirtier than the
/// towers.
fn factory() -> Mesh {
    let mut m = Mesh::default();
    city_part(
        &mut m,
        block([0.95, 0.05, 0.65], [0.0, -0.03, 0.0], CRUST),
        city::PLAIN,
    );
    barnacles(&mut m, 0.92, false);
    city_part(
        &mut m,
        block([0.88, 0.38, 0.58], [0.0, 0.48, 0.0], IRON),
        city::WINDOWS,
    );
    city_part(
        &mut m,
        block([0.92, 0.025, 0.62], [0.0, 0.88, 0.0], BRASS),
        city::PLAIN,
    );
    city_part(
        &mut m,
        block([0.86, 0.030, 0.56], [0.0, 0.92, 0.0], IRON),
        city::PLAIN,
    );
    // A sawtooth of lit skylights and their brass frames.
    let teeth = fewer(4, 2);
    for k in 0..teeth {
        let u = -0.63 + k as f32 * 1.26 / (teeth - 1).max(1) as f32;
        city_part(
            &mut m,
            block([0.105, 0.11, 0.52], [u, 1.01, 0.0], GLASS),
            city::PANES,
        );
        city_part(
            &mut m,
            block([0.018, 0.13, 0.55], [u - 0.11, 1.03, 0.0], BRASS),
            city::PLAIN,
        );
    }
    // Two stacks with their bands and flared mouths.
    for (x, z, r, top) in [(-0.50, 0.26, 0.13, 2.55), (0.48, 0.10, 0.10, 2.20)] {
        city_part(&mut m, drum(r, 0.90, top, 12, 6, IRON), city::PLAIN);
        let bands = fewer(3, 2);
        for k in 0..bands {
            let y = 1.10 + k as f32 * (top - 1.25) / (bands.max(2) - 1) as f32;
            city_part(
                &mut m,
                drum(r + 0.018, y, y + 0.035, 12, 6, BRASS),
                city::PLAIN,
            );
        }
        city_part(
            &mut m,
            drum(r + 0.055, top - 0.06, top + 0.02, 12, 6, BRASS),
            city::PLAIN,
        );
        beacon(&mut m, 0.022, [x, top + 0.08, z]);
    }
    // A run of pipes down one side and a riser into the hall.
    city_part(
        &mut m,
        moved(
            along_x(drum(0.045, -0.92, 0.92, 10, 5, VERDIGRIS)),
            [0.0, 0.30, -0.675],
        ),
        city::PLAIN,
    );
    for x in [-0.86, -0.30, 0.30, 0.86] {
        city_part(
            &mut m,
            moved(
                along_x(drum(0.06, -0.025, 0.025, 10, 5, BRASS)),
                [x, 0.30, -0.675],
            ),
            city::PLAIN,
        );
    }
    city_part(
        &mut m,
        moved(
            drum(0.045, 0.30, 0.92, 10, 5, VERDIGRIS),
            [0.66, 0.0, -0.675],
        ),
        city::PLAIN,
    );
    // Furnace doors, glowing from within on both long faces.
    for side in [-1.0f32, 1.0] {
        city_part(
            &mut m,
            block(
                [0.30, 0.20, 0.020],
                [0.0, 0.34, side * 0.595],
                [0.20, 0.17, 0.14],
            ),
            city::PLAIN,
        );
        city_part(
            &mut m,
            block([0.24, 0.15, 0.028], [0.0, 0.34, side * 0.607], GLASS),
            city::PANES,
        );
        for x in [-0.12, 0.12] {
            city_part(
                &mut m,
                block([0.014, 0.16, 0.012], [x, 0.34, side * 0.625], IRON),
                city::PLAIN,
            );
        }
    }
    m
}

/// The drowned city's picture palace: a ribbed round drum with neon fins
/// round its lower wall, a wide glass marquee ringed in light, a narrower
/// upper drum and a lit cupola. It is the city's night out.
fn theatre() -> Mesh {
    let mut m = Mesh::default();
    city_part(&mut m, drum(0.86, -0.35, 0.08, 26, 9, CRUST), city::PLAIN);
    barnacles(&mut m, 0.84, true);
    city_part(&mut m, drum(0.74, 0.06, 1.10, 26, 10, IRON), city::WINDOWS);
    city_part(&mut m, drum(0.80, 1.08, 1.13, 26, 10, BRASS), city::PLAIN);
    city_part(&mut m, drum(0.52, 1.13, 1.50, 20, 8, IRON), city::WINDOWS);
    city_part(&mut m, drum(0.58, 1.48, 1.53, 20, 8, BRASS), city::PLAIN);
    // Brass fins up the lower wall, every other one carrying a thin neon
    // strip: enough to mark the picture palace without turning it into a
    // fairground hoop.
    let fins = fewer(10, 5);
    for k in 0..fins {
        let a = k as f32 / fins as f32 * TAU;
        let (s, c) = a.sin_cos();
        let lit = k % 2 == 0;
        city_part(
            &mut m,
            block(
                [0.014, 0.34, 0.018],
                [0.752 * c, 0.56, 0.752 * s],
                if lit { WHITE } else { PIER },
            ),
            if lit { city::NEON } else { city::PLAIN },
        );
    }
    // The marquee: a brass fascia, a glass canopy beneath it and a thin neon
    // rim, all standing out over the pavement rather than round the whole
    // drum like a carousel roof.
    city_part(&mut m, drum(0.94, 1.06, 1.11, 26, 10, BRASS), city::PLAIN);
    city_part(&mut m, drum(0.91, 1.01, 1.05, 26, 10, GLASS), city::PANES);
    city_part(
        &mut m,
        moved(ring(0.915, 0.010, 26, WHITE), [0.0, 1.03, 0.0]),
        city::NEON,
    );
    for k in 0..4 {
        let a = (k as f32 - 1.5) * 0.22;
        city_part(
            &mut m,
            block(
                [0.012, 0.34, 0.012],
                [0.91 * a.sin(), 1.02, 0.91 * a.cos()],
                BRASS,
            ),
            city::PLAIN,
        );
    }
    // The entrance: a projecting doorway and canopy on the avenue side.
    for (z, w, h) in [(0.78, 0.24, 0.50), (0.84, 0.30, 0.16)] {
        city_part(
            &mut m,
            block([w, h * 0.5, 0.07], [0.0, h * 0.5 + 0.06, z], IRON),
            city::WINDOWS,
        );
    }
    city_part(
        &mut m,
        block([0.34, 0.016, 0.16], [0.0, 0.62, 0.84], GLASS),
        city::PANES,
    );
    city_part(
        &mut m,
        block([0.34, 0.010, 0.018], [0.0, 0.61, 0.92], WHITE),
        city::NEON,
    );
    // The cupola and its lantern.
    city_part(
        &mut m,
        moved(cupola(0.42, 0.40, 20, 7, GLASS), [0.0, 1.53, 0.0]),
        city::PANES,
    );
    city_part(&mut m, drum(0.10, 1.90, 2.02, 10, 5, BRASS), city::PLAIN);
    city_part(
        &mut m,
        moved(point(0.07, 0.18, 8, 4, BRASS), [0.0, 2.02, 0.0]),
        city::PLAIN,
    );
    beacon(&mut m, 0.028, [0.0, 2.23, 0.0]);
    m
}

/// A plain box of half-extents `size` about `centre`: straps, buckles and
/// the frame the divers' reservoir hangs on.
fn block(size: [f32; 3], centre: [f32; 3], colour: [f32; 3]) -> Mesh {
    extrude(
        &[[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]],
        2.0,
        colour,
    )
    .scaled(size)
    .map(
        move |p| [p[0] + centre[0], p[1] + centre[1], p[2] + centre[2]],
        |n| n,
    )
}

/// A diver's canvas suit from the hips to the neck, with the corselet's belt,
/// the frame on his back and the air reservoir it carries: the feet are at
/// y = 0, the copper helmet is a separate model on top.
fn diver_body() -> Mesh {
    let canvas = |y: f32, a: f32| {
        // Coarse canvas, a little darker in the folds and at the seams.
        let weave = 0.90 + 0.10 * ((a * 9.0).sin() * (y * 43.0).cos());
        [0.46 * weave, 0.40 * weave, 0.31 * weave]
    };
    let mut m = lathe(
        &[
            (0.0, 0.400),
            (0.074, 0.400),
            (0.080, 0.445),
            (0.072, 0.515),
            (0.075, 0.580),
            (0.086, 0.645),
            (0.100, 0.695),
            (0.098, 0.728),
            (0.0, 0.755),
        ],
        10,
        |_, _| 1.0,
        canvas,
        |_| [0.0; 2],
    )
    .scaled([1.0, 1.0, 0.66]);
    // A leather belt and its brass buckle.
    m.append(
        lathe(
            &[(0.0, 0.442), (0.081, 0.442), (0.083, 0.472), (0.0, 0.472)],
            10,
            |_, _| 1.0,
            |_, _| [0.24, 0.20, 0.15],
            |_| [0.0; 2],
        )
        .scaled([1.0, 1.0, 0.69]),
    );
    m.append(block(
        [0.010, 0.016, 0.022],
        [0.074, 0.457, 0.0],
        [0.64, 0.42, 0.22],
    ));
    // The reservoir sits on a flat frame against the small of his back.
    m.append(block(
        [0.010, 0.125, 0.090],
        [-0.076, 0.610, 0.0],
        [0.22, 0.23, 0.22],
    ));
    m.append(
        lathe(
            &[
                (0.0, 0.455),
                (0.030, 0.455),
                (0.043, 0.472),
                (0.047, 0.505),
                (0.047, 0.730),
                (0.043, 0.758),
                (0.0, 0.775),
            ],
            8,
            |_, _| 1.0,
            |y, _| {
                // Two iron bands round the tank.
                let band = if (y * 70.0).sin() > 0.6 { 0.88 } else { 1.0 };
                [0.30 * band, 0.31 * band, 0.33 * band]
            },
            |_| [0.0; 2],
        )
        .map(|p| [p[0] - 0.120, p[1], p[2]], |n| n),
    );
    // Its valve, and the hose curling up into the back of the helmet.
    m.append(rod(
        [-0.120, 0.775, 0.0],
        [-0.120, 0.802, 0.0],
        0.014,
        0.009,
        [0.46, 0.38, 0.24],
    ));
    m.append(rod(
        [-0.110, 0.774, 0.030],
        [-0.074, 0.824, 0.036],
        0.014,
        0.011,
        [0.16, 0.16, 0.15],
    ));
    m.append(rod(
        [-0.074, 0.824, 0.036],
        [-0.044, 0.850, 0.026],
        0.011,
        0.008,
        [0.16, 0.16, 0.15],
    ));
    m
}

/// The copper helmet: a domed crown, the corselet over the shoulders, its
/// neck ring, the boss and dark glass of the round faceplate, and the valve
/// and exhaust on top and at the back.
fn diver_helmet() -> Mesh {
    let copper = |y: f32, a: f32| {
        // Beaten copper, with a warmer band where the lamp catches the brow.
        let sheen = 0.86 + 0.12 * (a * 4.0 + y * 17.0).sin();
        [0.78 * sheen, 0.42 * sheen, 0.20 * sheen]
    };
    let mut m = lathe(
        &[
            (0.0, 0.735),
            (0.100, 0.735),
            (0.126, 0.755),
            (0.130, 0.773),
            (0.124, 0.795),
            (0.0, 0.795),
        ],
        10,
        |_, a| 1.0 + 0.010 * (a * 8.0).sin(),
        copper,
        |_| [0.0; 2],
    )
    .scaled([1.0, 1.0, 0.82]);
    m.append(lathe(
        &[(0.0, 0.790), (0.060, 0.790), (0.060, 0.803), (0.0, 0.803)],
        8,
        |_, _| 1.0,
        |_, _| [0.52, 0.32, 0.16],
        |_| [0.0; 2],
    ));
    // The crown, sat a little forward of the neck as the old diver's was.
    m.append(
        lathe(
            &[
                (0.0, 0.795),
                (0.080, 0.795),
                (0.099, 0.812),
                (0.106, 0.840),
                (0.106, 0.870),
                (0.099, 0.900),
                (0.084, 0.927),
                (0.060, 0.948),
                (0.0, 0.968),
            ],
            10,
            |_, _| 1.0,
            copper,
            |_| [0.0; 2],
        )
        .scaled([1.0, 1.0, 0.97])
        .map(|p| [p[0] + 0.030, p[1], p[2]], |n| n),
    );
    // The faceplate: a copper boss with the dark glass set into its face.
    m.append(rod(
        [0.090, 0.876, 0.0],
        [0.145, 0.876, 0.0],
        0.056,
        0.052,
        [0.72, 0.42, 0.21],
    ));
    m.append(rod(
        [0.145, 0.876, 0.0],
        [0.154, 0.876, 0.0],
        0.042,
        0.040,
        [0.24, 0.42, 0.44],
    ));
    m.append(rod(
        [0.030, 0.966, 0.0],
        [0.030, 0.982, 0.0],
        0.018,
        0.012,
        [0.58, 0.34, 0.16],
    ));
    // The exhaust pipe at the back that the bubbles stream from.
    m.append(rod(
        [-0.055, 0.905, 0.030],
        [-0.086, 0.918, 0.044],
        0.012,
        0.008,
        [0.46, 0.30, 0.17],
    ));
    m
}

/// One canvas limb of a diver's suit: from `between`'s start (0) to its end
/// (1), with cuffs at wrist and ankle. The same mesh serves every arm and
/// leg of the party.
fn diver_limb() -> Mesh {
    lathe(
        &[
            (0.0, 0.0),
            (0.86, 0.0),
            (0.80, 0.50),
            (0.88, 0.94),
            (0.82, 1.0),
            (0.0, 1.0),
        ],
        8,
        |_, _| 1.0,
        |y, a| {
            if !(0.06..=0.94).contains(&y) {
                [0.30, 0.26, 0.20]
            } else {
                let fold = 0.90 + 0.10 * ((a * 5.0).sin() * (y * 27.0).cos());
                [0.46 * fold, 0.40 * fold, 0.31 * fold]
            }
        },
        |_| [0.0; 2],
    )
}

/// A weighted diving boot, the ankle at the origin and the toe toward +x: a
/// lead sole, a leather upper and a brass toe cap.
fn diver_boot() -> Mesh {
    let mut m = extrude(
        &[
            [-0.045, -0.028],
            [0.062, -0.028],
            [0.076, -0.006],
            [0.048, 0.012],
            [0.018, 0.020],
            [0.018, 0.038],
            [-0.038, 0.038],
            [-0.048, 0.004],
        ],
        0.085,
        [0.11, 0.11, 0.12],
    );
    m.append(extrude(
        &[
            [-0.050, -0.034],
            [0.080, -0.034],
            [0.080, -0.022],
            [-0.050, -0.022],
        ],
        0.098,
        [0.18, 0.18, 0.19],
    ));
    m.append(extrude(
        &[
            [0.040, -0.020],
            [0.080, -0.020],
            [0.080, 0.014],
            [0.048, 0.018],
        ],
        0.092,
        [0.52, 0.38, 0.22],
    ));
    m
}

/// A giant squid's mantle and fins, the tip at +0.4 and the head end at 0.
fn mantle() -> Mesh {
    let mut m = loft(
        -0.06,
        0.42,
        14,
        10,
        |x| {
            let t = (x + 0.06) / 0.48;
            let r = 0.07 * (1.0 - t * t * 0.9).max(0.05) * (t * 6.0).clamp(0.6, 1.0);
            (0.0, r, r, r)
        },
        |x, up| {
            let v = 0.85 + 0.25 * ((x * 60.0).sin() * (up * 9.0).cos());
            [v, v, v]
        },
    );
    let fins = extrude(
        &[[0.28, 0.0], [0.36, 0.09], [0.42, 0.0], [0.36, -0.09]],
        0.008,
        [0.9; 3],
    )
    .laid_flat();
    m.append(fins);
    m
}

/// A manta ray, two units across the wings with the head at +x: a thick body
/// drawn out into thin, swept wings, the two horns of its cephalic fins either
/// side of the mouth and a whip of a tail. Black above, white below.
fn manta() -> Mesh {
    let smooth = |a: f32, b: f32, v: f32| {
        let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let mut m = loft(
        -0.34,
        0.34,
        16,
        20,
        move |x| {
            // Widest a little behind the middle, where the wings sweep back
            // to their tips; a blunt, broad head in front.
            let span = if x < -0.06 {
                (1.0 - ((x + 0.06) / 0.28).powi(2)).max(0.0).sqrt()
            } else {
                1.0 - 0.72 * ((x + 0.06) / 0.40).powf(1.3)
            };
            let t = (x + 0.34) / 0.68;
            let thick = 0.075 * (t * PI).sin().powf(0.5) + 0.004;
            (0.0, thick, thick * 0.55, span.max(0.03))
        },
        countershade(0.55, 6.5),
    )
    // The wings thin out away from the body.
    .map(
        move |p| {
            [
                p[0],
                p[1] * (1.0 - 0.8 * smooth(0.12, 0.55, p[2].abs())),
                p[2],
            ]
        },
        |n| n,
    )
    .smooth();
    let horn = extrude(
        &[[0.30, 0.0], [0.42, 0.01], [0.40, 0.03], [0.30, 0.03]],
        0.03,
        [0.6; 3],
    );
    let left = horn
        .clone()
        .map(|p| [p[0], p[1] - 0.02, p[2] + 0.22], |n| n);
    let right = horn.map(|p| [p[0], p[1] - 0.02, p[2] - 0.22], |n| n);
    let tail = lathe(
        &[(0.0, 0.0), (0.012, 0.0), (0.002, 0.55), (0.0, 0.56)],
        5,
        |_, _| 1.0,
        |_, _| [0.5; 3],
        |_| [0.0; 2],
    )
    .map(|p| [-0.30 - p[1], p[0], p[2]], |n| [-n[1], n[0], n[2]]);
    for part in [left, right, tail] {
        m.append(part);
    }
    m.with_aux(|p| {
        [
            1.0 - 2.0 * ((p[2].abs() - 0.15) / 0.85).clamp(0.0, 1.0),
            0.0,
        ]
    })
}

/// A green turtle, under a unit long with the head at +x: a high domed shell
/// of broad scutes, a short neck and a round head, long front flippers to row
/// with and small hind ones to steer, both drooping so they show side on.
fn turtle() -> Mesh {
    let mut m = loft(
        -0.36,
        0.50,
        30,
        20,
        |x| {
            if x < 0.26 {
                let t = (x + 0.36) / 0.62;
                let s = (t * PI).sin().powf(0.5);
                (0.0, 0.17 * s + 0.01, 0.05 * s + 0.01, 0.22 * s + 0.01)
            } else {
                // The neck, then the head swelling out round it.
                let t = (x - 0.26) / 0.24;
                let head = (((t - 0.35) / 0.65).clamp(0.0, 1.0) * PI).sin();
                let r = 0.040 + 0.030 * head;
                (0.015, r, r * 0.8, r * 0.95)
            }
        },
        |x, up| {
            if x >= 0.26 {
                // The head's large scales, pale at their edges.
                let t = (x - 0.26) / 0.24;
                let scale = ((t * 9.0).sin() * (up * 4.0).cos()).abs();
                let v = 0.95 + 0.4 * smooth(0.75, 1.0, scale);
                [v, v * 0.92, v * 0.72]
            } else if up > 0.0 {
                // The carapace's scutes, after a hawksbill's: five down the
                // spine, four either side and a ring of small ones round the
                // rim, each its own shade of amber with dark streaks
                // fanning out over it and dark seams between.
                let t = ((x + 0.36) / 0.62).clamp(0.0, 0.999);
                let (row, count) = if up > 0.82 {
                    (0u32, 5.0)
                } else if up > 0.42 {
                    (1, 4.0)
                } else {
                    (2, 11.0)
                };
                let f = t * count + if row == 1 { 0.5 } else { 0.0 };
                let (cell, local) = (f.floor(), f.fract());
                let edge = [0.82, 0.42]
                    .iter()
                    .map(|&b| (up - b).abs() * 4.0)
                    .fold(local.min(1.0 - local), f32::min);
                let seam = 1.0 - 0.5 * smooth(0.12, 0.0, edge);
                let shade = 0.8 + 0.45 * jitter(cell as u32 + row * 16, 77);
                let streak = ((local - 0.5) * 7.0 + up * 11.0 + cell * 2.3).sin();
                let streak = 1.0 - 0.38 * smooth(0.3, 0.9, streak);
                let v = shade * streak * seam;
                [v * 1.15, v * 0.95, v * 0.62]
            } else {
                // The plastron: pale cream.
                [2.0, 1.9, 1.35]
            }
        },
    );
    let front = extrude(
        &[
            [0.0, 0.0],
            [0.10, 0.06],
            [0.02, 0.48],
            [-0.08, 0.42],
            [-0.06, 0.05],
        ],
        0.018,
        [1.7, 1.6, 1.25],
    )
    .laid_flat();
    let hind = extrude(
        &[[0.0, 0.0], [0.05, 0.03], [-0.03, 0.17], [-0.10, 0.12]],
        0.015,
        [1.7, 1.6, 1.25],
    )
    .laid_flat();
    // Laid flat, the paddles reach out along -z, and droop by `droop`;
    // mirrored for the near side, and turned inside out again, as a mirror
    // turns their winding.
    let place = |part: &Mesh, x: f32, z: f32, droop: f32, mirror: bool| {
        let (s, c) = droop.sin_cos();
        let turn = move |v: [f32; 3]| [v[0], v[1] * c + v[2] * s, v[2] * c - v[1] * s];
        let flip = move |v: [f32; 3]| if mirror { [v[0], v[1], -v[2]] } else { v };
        let mut part = part.clone().map(
            move |p| {
                let q = flip(turn(p));
                [q[0] + x, q[1] - 0.01, q[2] + z]
            },
            move |n| flip(turn(n)),
        );
        if mirror {
            for t in part.indices.as_chunks_mut::<3>().0 {
                t.swap(1, 2);
            }
        }
        part
    };
    let parts = [
        place(&front, 0.14, -0.15, 0.45, false),
        place(&front, 0.14, 0.15, 0.45, true),
        place(&hind, -0.26, -0.13, 0.6, false),
        place(&hind, -0.26, 0.13, 0.6, true),
    ];
    for part in parts {
        m.append(part);
    }
    m.with_aux(|p| [1.0 - 2.0 * ((p[2].abs() - 0.18) / 0.4).clamp(0.0, 1.0), 0.0])
}

fn hull() -> Mesh {
    // A galleon's hull, one unit long: full in the waist, a raked bow, a
    // square stern and a deep keel. Planks show as bands of tone.
    loft(
        -0.5,
        0.55,
        20,
        14,
        |x| {
            let t = ((x + 0.5) / 1.05).clamp(0.0, 1.0);
            let beam = 0.13
                * (1.0 - (2.0 * t - 0.9).powi(2))
                    .max(0.0)
                    .sqrt()
                    .max(if x < -0.45 { 0.10 } else { 0.0 });
            let depth = 0.12 * (1.0 - (2.0 * t - 1.0).powi(4)).max(0.0) + 0.01;
            (0.0, 0.05, depth, beam.max(0.01))
        },
        |_, up| {
            let band = ((up * 9.0).sin() * 0.5 + 0.5) * 0.25 + 0.8;
            [band, band * 0.95, band * 0.9]
        },
    )
}

fn sail() -> Mesh {
    // A torn, bellied square sail hanging from its yard: x across, y down.
    let mut m = Mesh::default();
    let n = 6;
    let mut grid = vec![vec![0u32; n + 1]; n + 1];
    for (j, row) in grid.iter_mut().enumerate() {
        for (i, cell) in row.iter_mut().enumerate() {
            let x = i as f32 / n as f32 * 2.0 - 1.0;
            let y = -(j as f32 / n as f32);
            let belly = (1.0 - x * x) * (-y) * 0.25;
            // The lower edge is in tatters.
            let torn = if j == n {
                -0.25 * jitter(i as u32, 77)
            } else {
                0.0
            };
            *cell = m.vertex(
                [x, y - torn, belly],
                [1.0 - 0.15 * jitter((i * 7 + j) as u32, 5); 3],
                [0.0, -y],
            );
        }
    }
    for j in 0..n {
        for i in 0..n {
            m.quad(
                grid[j][i],
                grid[j][i + 1],
                grid[j + 1][i + 1],
                grid[j + 1][i],
            );
        }
    }
    m.smooth()
}

fn fan() -> Mesh {
    // A gorgonian sea fan (Gorgonia): a short trunk forking again and again
    // in one plane into a fine net, its branches fused across by twigs where
    // they grow close, so the fan reads as lace and the water shows through.
    // Flat ribbons facing z, lit from either side as the fins are. About a
    // unit tall and a unit to either side.
    let mut m = Mesh::default();
    // Five forkings: the net's look for a tenth of the triangles of seven,
    // the fans being many (each is about 110 triangles).
    let levels = fewer(5, 3) as u32;
    let mut ends: Vec<Vec<[f32; 2]>> = vec![Vec::new(); levels as usize + 1];
    // (from, heading from upright, length, width, level, the branch's own
    // number for its jitter)
    let mut grow = vec![([0.0f32, 0.0f32], 0.0f32, 0.2f32, 0.04f32, 0u32, 1u32)];
    while let Some((a, heading, long, wide, level, id)) = grow.pop() {
        let b = [a[0] + heading.sin() * long, a[1] + heading.cos() * long];
        let narrow = (wide * 0.72).max(0.009);
        let tone = 0.8 + 0.4 * level as f32 / levels as f32;
        ribbon(&mut m, a, b, [wide, narrow], tone);
        ends[level as usize].push(b);
        if level == levels {
            continue;
        }
        for (side, salt) in [(-1.0f32, 0u32), (1.0, 1)] {
            let id = id * 2 + salt;
            // Narrow forks, so the branches run side by side up the fan
            // and the net is close.
            let fork = 0.20 + 0.14 * jitter(id, 9300);
            // Kept to the fan's half-disc, the outer branches turned up.
            let heading = (heading + side * fork).clamp(-1.45, 1.45);
            let long = long * (0.80 + 0.12 * jitter(id, 9301));
            grow.push((b, heading, long, narrow, level + 1, id));
        }
    }
    // The fused twigs: each fork of the outer levels joined to the
    // nearest on its own level or the one before, when they are close, so
    // the branches knit into a net.
    let gap = |p: [f32; 2], q: [f32; 2]| (q[0] - p[0]).hypot(q[1] - p[1]);
    for level in 3..ends.len() {
        for (n, &p) in ends[level].iter().enumerate() {
            let mut near: Vec<[f32; 2]> = ends[level]
                .iter()
                .enumerate()
                .filter(|&(k, _)| k > n)
                .map(|(_, &q)| q)
                .chain(ends[level - 1].iter().copied())
                .filter(|&q| gap(p, q) > 1e-4 && gap(p, q) < 0.16)
                .collect();
            near.sort_by(|&q, &r| gap(p, q).total_cmp(&gap(p, r)));
            for q in near.into_iter().take(1) {
                ribbon(&mut m, p, q, [0.007; 2], 1.1);
            }
        }
    }
    for v in &mut m.vertices {
        v.normal = [0.0, 0.0, -1.0];
    }
    m
}

/// A flat ribbon in the z = 0 plane from `a` to `b`, `wide` across at each
/// end, for the branches of a fan. Its sway follows its height.
fn ribbon(m: &mut Mesh, a: [f32; 2], b: [f32; 2], wide: [f32; 2], tone: f32) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = dx.hypot(dy).max(1e-5);
    let across = [-dy / length * 0.5, dx / length * 0.5];
    let mut end = |p: [f32; 2], w: f32| {
        [-1.0, 1.0].map(|k| {
            m.vertex(
                [p[0] + across[0] * w * k, p[1] + across[1] * w * k, 0.0],
                [tone; 3],
                [0.0, p[1].clamp(0.0, 1.0)],
            )
        })
    };
    let [a0, a1] = end(a, wide[0]);
    let [b0, b1] = end(b, wide[1]);
    m.quad(a0, a1, b1, b0);
}

/// A sea cucumber a unit long along x: a plump, soft body, flat beneath
/// and tapering to either end, its back studded with warty papillae and a
/// ring of short feeding tentacles round the mouth at +x.
fn cucumber() -> Mesh {
    let mut m = blob(
        2,
        |p| {
            let t = p[0];
            // Fullest a little behind the middle, narrowing to the mouth.
            let girth = 0.2 * (1.0 - 0.35 * t * t) * (1.0 - 0.12 * t);
            let y = if p[1] < 0.0 { p[1] * 0.35 } else { p[1] };
            [t * 0.5, (y + 0.35) * girth * 0.85, p[2] * girth]
        },
        |p, _| [0.7 + 0.35 * p[1].max(0.0); 3].map(|c: f32| 1.05 - c * 0.3),
    );
    let warts = fewer(20, 6) as u32;
    for i in 0..warts {
        let t = (i as f32 + 0.5) / warts as f32 * 2.0 - 1.0;
        let a = (jitter(i, 9500) - 0.5) * 1.9;
        let girth = 0.2 * (1.0 - 0.35 * t * t) * (1.0 - 0.12 * t);
        let base = [t * 0.46, (0.35 + a.cos()) * girth * 0.85, a.sin() * girth];
        let up = [0.0, a.cos(), a.sin()];
        let tall = 0.035 + 0.03 * jitter(i, 9501);
        let tip = [0.0, 1.0, 2.0].map(|k| base[k as usize] + up[k as usize] * tall);
        let r = 0.022;
        let corners = [0.0f32, 1.0, 2.0].map(|k| {
            let b = k * TAU / 3.0;
            [
                base[0] + r * b.cos(),
                base[1] - up[2] * r * b.sin(),
                base[2] + up[1] * r * b.sin(),
            ]
        });
        let aux = |q: [f32; 3]| [0.0, (q[1] * 3.0).clamp(0.0, 1.0)];
        let top = m.vertex(tip, [1.1; 3], aux(tip));
        let foot = corners.map(|c| m.vertex(c, [1.1; 3], aux(c)));
        for k in 0..3 {
            m.tri(foot[k], foot[(k + 1) % 3], top);
        }
    }
    // The tentacles: a ring of short pale stubs round the mouth.
    let mouth = [0.5, 0.06, 0.0];
    for k in 0..fewer(8, 4) {
        let b = k as f32 / fewer(8, 4) as f32 * TAU;
        let root = [mouth[0], mouth[1] + 0.05 * b.cos(), 0.05 * b.sin()];
        let tip = [mouth[0] + 0.07, mouth[1] + 0.09 * b.cos(), 0.09 * b.sin()];
        let side = [0.0, -0.012 * b.sin(), 0.012 * b.cos()];
        m.flat(
            [
                [root[0], root[1] - side[1], root[2] - side[2]],
                [root[0], root[1] + side[1], root[2] + side[2]],
                tip,
            ],
            [1.4; 3],
            |q| [0.0, (q[1] * 3.0).clamp(0.0, 1.0)],
        );
    }
    m.smooth()
}

/// A sea urchin about a unit across: a squat dark test bristling with
/// spines, longest round its waist, none underneath where it sits.
fn urchin() -> Mesh {
    let mut m = blob(
        2,
        |p| [p[0] * 0.55, p[1] * 0.38, p[2] * 0.55],
        |_, _| [0.8; 3],
    );
    let spines = fewer(44, 14) as u32;
    for i in 0..spines {
        // Spread evenly over the upper part of the test (a Fibonacci spiral).
        let t = (i as f32 + 0.5) / spines as f32;
        let up = 0.95 - 1.1 * t;
        let ring = (1.0 - up * up).max(0.0).sqrt();
        let a = i as f32 * 2.399_963;
        let dir = Vec3::new(ring * a.cos(), up, ring * a.sin());
        let base = Vec3::new(dir.x * 0.52, dir.y * 0.36, dir.z * 0.52);
        let long = 0.45 + 0.25 * ring + 0.1 * jitter(i, 9400);
        let tip = base + dir.normalize() * long;
        // A thin three-sided spike round the spine's own axis.
        let side = dir.cross(Vec3::Y).normalize_or(Vec3::X);
        let other = dir.cross(side).normalize();
        let corners = [0.0f32, 1.0, 2.0].map(|k| {
            let b = k * TAU / 3.0;
            base + (side * b.cos() + other * b.sin()) * 0.035
        });
        // Four shared corners a spine: the urchins are many.
        let aux = |q: Vec3| [0.0, (q.y + 0.4).clamp(0.0, 1.0)];
        let top = m.vertex(tip.to_array(), [0.9; 3], aux(tip));
        let foot = corners.map(|c| m.vertex(c.to_array(), [0.9; 3], aux(c)));
        for k in 0..3 {
            m.tri(foot[k], foot[(k + 1) % 3], top);
        }
    }
    m.smooth()
}

/// A sea pen (`Model::SeaPen`), a unit tall, after Pennatula: a bare stalk
/// swollen where it is dug into the floor, then the rachis, leaning a
/// little, with soft leaves of polyps in two rows up its sides, broadest a
/// third of the way up and small at the top, each swept up and curled at
/// its tip so the whole reads as a quill, not a stalk of spikes. Its sway
/// follows its height.
fn sea_pen() -> Mesh {
    let pale = [1.0, 0.92, 0.80];
    let lean = |f: f32| Vec3::new(0.05 * f * f, f, 0.0);
    let stalk: Vec<Knot> = (0..7)
        .map(|j| {
            let f = j as f32 / 6.0;
            let bulb = 0.014 * (-((f - 0.12) / 0.1).powi(2)).exp();
            Knot {
                at: lean(f),
                radius: 0.03 * (1.0 - 0.7 * f) + bulb,
                colour: pale,
                aux: [0.0, f],
            }
        })
        .collect();
    let mut m = tube(&stalk, 6, 4);
    let mut leaves = Mesh::default();
    let pairs = fewer(18, 8);
    for i in 0..pairs {
        let t = (i as f32 + 0.5) / pairs as f32;
        let f = 0.30 + 0.68 * t;
        let long = 0.04 + 0.17 * (std::f32::consts::PI * t.powf(0.7)).sin();
        let deep = 0.035 * (1.0 - 0.4 * t);
        let root = lean(f);
        for side in [-1.0f32, 1.0] {
            // Each row turned a little toward the viewer's side, so the
            // two read as a feather from most bearings.
            let turn = side * 0.35 + 0.15 * (jitter(i as u32, 9500) - 0.5);
            let out = Vec3::new(side * turn.cos(), 0.0, turn.sin());
            let at = |r: f32, up: f32| {
                // Swept up, more so toward the tip, which curls over.
                let p = root + out * (r * long) + Vec3::Y * (0.55 * r * r * long + up);
                let f = p.y.clamp(0.0, 1.0);
                (p, f)
            };
            let tint = |r: f32| {
                let k = 0.82 + 0.18 * r;
                [k, k * 0.86, k * 0.74]
            };
            let rows = [0.0, 0.35, 0.7, 1.0];
            let mut prev: Option<[u32; 2]> = None;
            for &r in &rows {
                let half = deep * (1.0 - 0.75 * r * r);
                let pair = [-half, half].map(|up| {
                    let (p, f) = at(r, up);
                    leaves.vertex(p.to_array(), tint(r), [0.0, f])
                });
                if let Some(q) = prev {
                    leaves.quad(q[0], pair[0], pair[1], q[1]);
                }
                prev = Some(pair);
            }
        }
    }
    m.append(leaves.smooth());
    m
}

/// A stalked crinoid (`Model::Crinoid`), a unit tall: a slender jointed
/// stalk, the cup at its top, and ten arms out of it, bowed up and out and
/// drooping at their tips as a parachute set against the current, each
/// fringed with short pinnules in two rows, so the crown is a feathery fan
/// rather than a star of spikes. Its sway follows its height.
fn crinoid() -> Mesh {
    let stalk_top = 0.62;
    let stalk: Vec<Knot> = (0..5)
        .map(|j| {
            let f = j as f32 / 4.0;
            Knot {
                at: Vec3::new(0.02 * (f * 2.5).sin(), f * stalk_top, 0.0),
                radius: 0.016 * (1.0 - 0.3 * f),
                colour: [0.62, 0.58, 0.50],
                aux: [0.0, f * stalk_top],
            }
        })
        .collect();
    let mut m = tube(&stalk, 5, 3);
    let calyx = Vec3::new(0.02 * 2.5f32.sin(), stalk_top, 0.0);
    m.append(
        sphere_with(0, |_| 1.0, |_| [0.9; 3])
            .scaled([0.035, 0.03, 0.035])
            .map(|p| (Vec3::from_array(p) + calyx).to_array(), |n| n),
    );
    let arms = fewer(10, 6);
    let knots = fewer(7, 4);
    let mut pinnules = Mesh::default();
    for k in 0..arms {
        let a = (k as f32 + 0.3 * jitter(k as u32, 9510)) / arms as f32 * TAU;
        let out = Vec3::new(a.cos(), 0.0, a.sin());
        let reach = 0.26 + 0.06 * jitter(k as u32, 9511);
        let point = |s: f32| calyx + out * (reach * s) + Vec3::Y * (0.30 * s - 0.26 * s * s * s);
        let path: Vec<Knot> = (0..knots)
            .map(|j| {
                let s = j as f32 / (knots - 1) as f32;
                let p = point(s);
                Knot {
                    at: p,
                    radius: 0.008 * (1.0 - 0.6 * s),
                    colour: [1.0, 0.96, 0.9],
                    aux: [0.0, p.y.clamp(0.0, 1.0)],
                }
            })
            .collect();
        m.append(tube(&path, 3, 3));
        // The pinnules: short sheets either side of the arm, leaning on
        // toward its tip.
        let n = fewer(9, 4);
        for i in 0..n {
            let s = 0.12 + 0.85 * (i as f32 + 0.5) / n as f32;
            let p = point(s);
            let along = (point(s + 0.02) - point(s - 0.02)).normalize();
            let side = along.cross(Vec3::Y).normalize_or(Vec3::X);
            let long = 0.05 * (1.0 - 0.5 * s);
            for k2 in [-1.0f32, 1.0] {
                let tip = p + (side * k2 * 0.8 + along * 0.6) * long;
                let w = along * 0.006;
                let aux = |q: Vec3| [0.0, q.y.clamp(0.0, 1.0)];
                let a0 = pinnules.vertex((p - w).to_array(), [1.0; 3], aux(p));
                let a1 = pinnules.vertex((p + w).to_array(), [1.0; 3], aux(p));
                let b0 = pinnules.vertex((tip - w * 0.3).to_array(), [0.92; 3], aux(tip));
                let b1 = pinnules.vertex((tip + w * 0.3).to_array(), [0.92; 3], aux(tip));
                pinnules.quad(a0, a1, b1, b0);
            }
        }
    }
    m.append(pinnules.smooth());
    m
}

/// A cluster of halite (`Model::Halite`), about a unit across and half a
/// unit high: cubes of rock salt grown into one another at odd angles out of
/// the crust. The bigger ones are hoppers, their edges grown on faster than
/// their faces, so each face is sunk between raised rims, as salt grows when
/// the brine starves it.
fn halite() -> Mesh {
    let mut m = Mesh::default();
    let n = fewer(7, 4);
    for k in 0..n {
        let j = |salt: u32| jitter(k as u32, salt);
        let s = if k == 0 { 0.24 } else { 0.07 + 0.11 * j(9700) };
        let a = j(9701) * TAU;
        let r = if k == 0 { 0.0 } else { 0.16 + 0.24 * j(9702) };
        let centre = Vec3::new(a.cos() * r, s * (0.2 + 0.5 * j(9703)), a.sin() * r);
        let tone = 0.88 + 0.12 * j(9704);
        let colour = [tone, tone * 0.98, tone * 0.94];
        let mut cube = Mesh::default();
        if s > 0.12 {
            // The hopper: twelve edge bars round a cube sunk a little inside
            // them.
            let e = 0.2 * s;
            cube.append(block([s - e * 1.2; 3], [0.0; 3], colour.map(|c| c * 0.9)));
            for axis in 0..3 {
                for (u, v) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    let mut size = [e; 3];
                    let mut at = [0.0; 3];
                    size[axis] = s;
                    at[(axis + 1) % 3] = u * (s - e);
                    at[(axis + 2) % 3] = v * (s - e);
                    cube.append(block(size, at, colour));
                }
            }
        } else {
            cube = block([s; 3], [0.0; 3], colour);
        }
        let q = glam::Quat::from_euler(
            glam::EulerRot::YXZ,
            j(9705) * TAU,
            (j(9706) - 0.5) * 1.2,
            (j(9707) - 0.5) * 1.2,
        );
        let turn = move |p: [f32; 3]| (q * Vec3::from_array(p)).to_array();
        m.append(cube.map(move |p| (q * Vec3::from_array(p) + centre).to_array(), turn));
    }
    m.with_aux(|p| [0.0, p[1].clamp(0.0, 1.0)])
}

/// A brine chimney (`Model::SaltChimney`), a unit tall: a gnarled spire of
/// salt crust built up round a seep, flared and knobbled at its foot, bent
/// as it grew, its top a little crater where the brine wells out and runs
/// down it, staining the white crust ochre.
fn salt_chimney() -> Mesh {
    let mut m = salt_spire(0, 1.0, 1.0);
    // Offshoots, where the seep found another way out through the crust,
    // leaning off the main spire low down.
    for k in 0..2u32 {
        let a = 2.0 + 2.6 * k as f32 + jitter(k, 9723);
        let s = 0.35 + 0.2 * jitter(k, 9724);
        let tip = 0.35 + 0.25 * jitter(k, 9725);
        let (sa, ca) = a.sin_cos();
        m.append(salt_spire(k + 1, s, tip).map(
            move |p| {
                // Leaning out from the main spire as it rises.
                let out = 0.16 + 0.25 * p[1];
                [p[0] + ca * out, p[1], p[2] + sa * out]
            },
            |n| n,
        ));
    }
    // Knobs of crust round the foot.
    for k in 0..fewer(6, 3) {
        let a = (k as f32 + 0.5 * jitter(k as u32, 9720)) / 6.0 * TAU;
        let s = 0.06 + 0.05 * jitter(k as u32, 9721);
        let r = 0.20 + 0.06 * jitter(k as u32, 9722);
        m.append(
            sphere_with(
                1,
                |p| 1.0 + 0.2 * (p[0] * 5.0 + p[2] * 3.0).sin(),
                |_| [0.93, 0.91, 0.86],
            )
            .scaled([s, s * 0.7, s])
            .map(
                |p| [p[0] + a.cos() * r, p[1] + 0.01, p[2] + a.sin() * r],
                |n| n,
            )
            .with_aux(|p| [0.0, p[1].max(0.0)]),
        );
    }
    m
}

/// One spire of a brine chimney, `size` across its foot as the main one's
/// and `tall` high: lumpy, flared at the foot, bent, a crater at its top.
fn salt_spire(salt: u32, size: f32, tall: f32) -> Mesh {
    let rings = fewer(16, 7);
    let mut profile: Vec<(f32, f32)> = (0..rings)
        .map(|j| {
            let f = j as f32 / (rings - 1) as f32;
            let r = 0.07 + 0.06 * (1.0 - f) + 0.22 * (1.0 - f).powi(5);
            (r * size, f * 0.96 * tall)
        })
        .collect();
    // The lip, and down into the crater.
    profile.push((0.060 * size, tall));
    profile.push((0.035 * size, tall - 0.03));
    profile.push((0.0, tall - 0.08));
    // Lumps in the crust, and beads of it in rows where it grew in spurts.
    let phase = jitter(salt, 9726) * TAU;
    let lumpy = move |y: f32, a: f32| {
        let y = y / tall;
        1.0 + 0.24 * (a * 3.0 + y * 7.0 + phase).sin() * (a * 2.0 - y * 5.0 + 1.0).cos()
            + 0.12 * (a * 7.0 - y * 13.0 + phase).sin()
            + 0.10 * (y * 31.0).sin().abs()
    };
    // Ochre where the brine spills over and runs down three channels.
    let colour = move |y: f32, a: f32| {
        let run = (0.5 + 0.5 * (a * 3.0 + 0.6 + phase).sin()).powi(3);
        let stain = (smooth(0.4, 1.0, y / tall) * (0.3 + 0.7 * run)).min(1.0);
        mix3([0.95, 0.93, 0.88], [0.72, 0.52, 0.30], stain * 0.8)
    };
    let bend = 0.08 * (1.0 + jitter(salt, 9727));
    lathe_down_to(&profile, 12, 6, lumpy, colour, |y| [0.0, y]).map(
        // Bent over a little as it grew.
        move |p| [p[0] + bend * p[1] * p[1], p[1], p[2] + 0.03 * p[1]],
        |n| n,
    )
}

/// A stalactite (`Model::Stalactite`), a unit long and a quarter of a unit
/// across at its root: the root flares out to run into
/// the ceiling it hangs from, the shaft tapers in rings where it grew in
/// spells, with a bulge or two where the drip ran thicker, to a point.
fn stalactite() -> Mesh {
    let profile = [
        (0.70, 0.0),
        (0.50, 0.03),
        (0.37, 0.08),
        (0.30, 0.16),
        (0.26, 0.28),
        (0.24, 0.38),
        (0.17, 0.52),
        (0.15, 0.62),
        (0.09, 0.78),
        (0.05, 0.90),
        (0.0, 1.0),
    ];
    let lumpy = |y: f32, a: f32| {
        1.0 + 0.12 * (a * 3.0 + y * 9.0).sin()
            + 0.06 * (a * 5.0 - y * 4.0).sin()
            + 0.08 * (y * 23.0).sin().abs()
    };
    lathe_down_to(&profile, 9, 5, lumpy, |_, _| [1.0; 3], |y| [0.0, y]).scaled([0.35, 1.0, 0.35])
}

/// A bed of mussels (`Model::Mussels`), a unit across: the seep mussels that
/// ring a brine pool's shore, crowded shoulder to shoulder, each a dark
/// wedge of a shell stood on its hinge end and leaning out, the bed a band
/// round the edge of a unit circle so it can be laid round a pan.
fn mussels() -> Mesh {
    let mut m = Mesh::default();
    let n = fewer(48, 16);
    for k in 0..n {
        let j = |salt: u32| jitter(k as u32, salt);
        let a = (k as f32 + 0.8 * j(9730)) / n as f32 * TAU;
        let r = 0.86 + 0.16 * j(9731);
        let len = 0.07 + 0.04 * j(9732);
        let lean = 0.5 + 0.4 * j(9733);
        let twist = j(9734) * TAU;
        // A shell: an egg drawn to a point at the hinge, flattened side to
        // side, black-brown with a horn-coloured edge.
        let shell = sphere_with(
            1,
            |p| 1.0 - 0.35 * smooth(0.2, -1.0, p[1]),
            |p| {
                let edge = smooth(0.6, 0.95, p[0].abs());
                mix3([0.10, 0.08, 0.07], [0.42, 0.34, 0.22], edge * 0.6)
            },
        )
        .scaled([len * 0.45, len, len * 0.22]);
        let q = glam::Quat::from_rotation_y(-a + twist * 0.3) * glam::Quat::from_rotation_z(-lean);
        let at = Vec3::new(a.cos() * r, len * 0.5, a.sin() * r);
        let turn = move |p: [f32; 3]| (q * Vec3::from_array(p)).to_array();
        m.append(shell.map(move |p| (q * Vec3::from_array(p) + at).to_array(), turn));
    }
    m.with_aux(|p| [0.0, p[1].clamp(0.0, 1.0)])
}

/// The anglerfish's lure: where the tip of its rod is, in the model's
/// frame, for the glow the placer hangs there.
pub const ANGLER_LURE: [f32; 3] = [1.12, 0.52, 0.0];

/// A deep-sea anglerfish (`Model::Angler`) after Melanocetus: two long from
/// tail to jaw, nearly all head. The body balloons behind the eyes and
/// tapers to a small tail; the lower jaw juts past the upper and the mouth
/// gapes, black inside, ringed with long, needle fangs, the lower ones
/// standing up outside the upper lip; the rod (illicium) springs from the
/// brow and arches forward over the mouth to the lure, where the placer's
/// glow hangs. Soft, velvety black-brown; its sway follows its length.
fn angler() -> Mesh {
    let mut m = loft(
        -0.95,
        0.92,
        12,
        10,
        |x| {
            let t = (x + 0.95) / 1.87;
            // Round and huge forward of the middle, pinched to the tail.
            let bulk = (t * PI * 0.92).sin().powf(1.6);
            let h = 0.04 + 0.50 * bulk * smooth(0.0, 0.45, t);
            // The jaw hangs below the head's line toward the front.
            let jaw = 0.10 * smooth(0.55, 0.95, t);
            (-0.5 * jaw, h, h * 1.05 + jaw, h * 0.80)
        },
        |x, up| {
            // The gape: black where the mouth opens across the front.
            let mouth = smooth(0.55, 0.75, x) * (1.0 - smooth(0.05, 0.3, (up + 0.15).abs()));
            let v = 0.85 + 0.15 * up;
            [v * (1.0 - 0.85 * mouth); 3]
        },
    );
    // The fangs: needles round the gape, the lower ones longer and standing
    // up and out, the upper ones hanging.
    let mut teeth = Mesh::default();
    let fangs = fewer(16, 8);
    for i in 0..fangs {
        let f = (i as f32 + 0.5) / fangs as f32 * 2.0 - 1.0;
        for (lower, base_y, long) in [(true, -0.30, 0.26), (false, 0.08, 0.17)] {
            let across = f * 0.36;
            let x = 0.86 - 0.22 * f * f;
            let base = Vec3::new(x, base_y, across);
            let long = long * (0.6 + 0.5 * jitter(i as u32 + 40 * lower as u32, 9700));
            let dir = if lower {
                Vec3::new(0.35, 1.0, 0.15 * f)
            } else {
                Vec3::new(0.25, -1.0, 0.1 * f)
            }
            .normalize();
            let tip = base + dir * long;
            let side = Vec3::new(0.0, 0.0, 0.018);
            let aux = |q: Vec3| [q.x, 0.0];
            let a = teeth.vertex((base - side).to_array(), [1.6; 3], aux(base));
            let b = teeth.vertex((base + side).to_array(), [1.6; 3], aux(base));
            let c = teeth.vertex(tip.to_array(), [1.8; 3], aux(tip));
            teeth.tri(a, b, c);
        }
    }
    m.append(teeth.smooth());
    // The rod, from the brow up and over, and the lure's bulb.
    let rod: Vec<Knot> = (0..6)
        .map(|j| {
            let t = j as f32 / 5.0;
            let a = t * 2.4;
            Knot {
                at: Vec3::new(
                    0.40 + 0.72 * (a * 0.5).sin() * t.sqrt(),
                    0.42 + 0.30 * a.sin() * (1.0 - 0.25 * t),
                    0.0,
                ),
                radius: 0.022 * (1.0 - 0.6 * t),
                colour: [0.9; 3],
                aux: [0.5, 0.0],
            }
        })
        .collect();
    m.append(tube(&rod, 4, 3));
    m.append(
        sphere_with(1, |_| 1.0, |_| [2.2, 2.2, 2.0])
            .scaled([0.055; 3])
            .map(
                |p| (Vec3::from_array(p) + Vec3::from_array(ANGLER_LURE)).to_array(),
                |n| n,
            ),
    );
    // A ragged tail and the small pectorals behind the head.
    let tail = extrude(
        &[[-0.88, 0.0], [-1.08, 0.22], [-1.0, 0.0], [-1.08, -0.2]],
        0.01,
        [0.8; 3],
    );
    let pectoral = extrude(
        &[[0.05, -0.05], [-0.18, 0.02], [-0.16, -0.18]],
        0.01,
        [0.8; 3],
    )
    .map(|p| [p[0], p[1], p[2] + 0.38], |n| n);
    m.append(tail);
    m.append(pectoral);
    m.with_aux(|p| [p[0], 0.0])
}

/// An icosphere bent into any shape: `shape` moves each point of the unit
/// sphere, `colour` tints it by where it ended up. One subdivision fewer at
/// each coarser level, so near the window the shape gets its vertices and far
/// off it costs few; the normals are smoothed across the whole surface.
fn blob(
    subdivisions: u32,
    shape: impl Fn([f32; 3]) -> [f32; 3],
    colour: impl Fn([f32; 3], [f32; 3]) -> [f32; 3],
) -> Mesh {
    let corners = icosphere(subdivisions.saturating_sub(COARSER.get()));
    let mut m = Mesh::default();
    let mut index = std::collections::HashMap::new();
    for p in corners {
        let key = (
            (p[0] * 1e5) as i32,
            (p[1] * 1e5) as i32,
            (p[2] * 1e5) as i32,
        );
        let i = *index.entry(key).or_insert_with(|| {
            let q = shape(p);
            m.vertex(q, colour(p, q), [0.0, (q[1] + 1.0).clamp(0.0, 1.0)])
        });
        m.indices.push(i);
    }
    m.smooth()
}

/// A pressure ridge of the pack, hanging from y = 0 down to about y = -1,
/// along x from -1 to 1 and z from -1 to 1: broken floes rafted together and
/// worn smooth by the water, so a row of rounded lobes of different depths
/// under a flat top that meets the sheet, never the sharp slabs of new ice.
/// Its colour is the light that comes through it: pale blue-white where it
/// is thin, by the sheet and at its rounded edges, a deeper glacial blue
/// down its thick middle, as daylight scattered in ice is.
fn keel() -> Mesh {
    // The lobes: (centre along x, across z, how deep, how wide): blocks of
    // rubble jammed under the ridge, overlapping into one rounded mass that
    // is deepest along the middle, as a ridge's keel hangs in a broad V.
    let lobes: Vec<(f32, f32, f32, f32)> = (0..9u32)
        .map(|i| {
            let c = -0.9 + 1.8 * (i as f32 + 0.5 * jitter(i, 31)) / 8.5;
            let across = (jitter(i, 34) - 0.5) * 0.7;
            let deep = (0.35 + 0.65 * (1.0 - c * c)) * (0.55 + 0.45 * jitter(i, 32));
            (c, across, deep, 0.22 + 0.20 * jitter(i, 33))
        })
        .collect();
    let depth = move |x: f32, z: f32| {
        lobes
            .iter()
            .map(|&(c, a, deep, w)| {
                // Flat-bellied with rounded shoulders, a worn block, rather
                // than a bell that hangs to a point.
                let r2 = ((x - c) / w).powi(2) + ((z - a) / (w * 2.2)).powi(2);
                deep * (-r2 * r2).exp()
            })
            .fold(0.12f32, f32::max)
    };
    // Smooth lumps, so no two lobes are the same and no face is flat.
    let lumps = |p: [f32; 3]| {
        (p[0] * 5.3 + 1.7).sin() * (p[2] * 4.1 + 0.3).cos() * 0.5
            + (p[0] * 2.3 - p[1] * 6.1 + 2.0).sin() * 0.3
            + (p[2] * 7.7 + p[1] * 3.3).sin() * 0.2
    };
    let shape = move |p: [f32; 3]| {
        let wobble = lumps(p);
        // A ragged outline where it meets the sheet, not an ellipse.
        let a = p[2].atan2(p[0]);
        let outline = 1.0 + 0.10 * (a * 3.0 + 0.7).sin() + 0.06 * (a * 7.0 + 2.1).sin();
        let x = p[0] * outline * (1.0 + 0.04 * wobble);
        let z = p[2] * outline * (0.85 + 0.08 * wobble);
        let y = if p[1] >= 0.0 {
            // The top lies flat against the sheet's underside.
            0.03 * p[1]
        } else {
            // Hanging down: the sides fall steeply from the sheet and round
            // over into the keel's belly, lumpy with blocks.
            let down = (-p[1]).powf(0.6);
            -down * depth(x, z) * (1.0 + 0.18 * wobble)
        };
        [x, y, z]
    };
    blob(3, shape, |_, q| {
        let thick = (-q[1]).clamp(0.0, 1.0);
        let edge = (q[0] * q[0] + q[2] * q[2]).sqrt().min(1.0);
        let thin = (1.0 - thick).max(edge * edge * 0.6);
        // Glacial blue in the thick of it, pale where the light gets through.
        let deep = [0.48, 0.78, 0.96];
        let pale = [0.92, 1.0, 1.0];
        let t = thin.powf(1.5);
        [
            deep[0] + (pale[0] - deep[0]) * t,
            deep[1] + (pale[1] - deep[1]) * t,
            deep[2] + (pale[2] - deep[2]) * t,
        ]
    })
}

/// A sister of the Nautilus, one unit long with the spur at +0.5: a spindle of
/// iron plates, its stern drawn to a point for the screw's shaft, its bow to
/// the ram; a long platform along its back with the pilot's cage forward and
/// the lantern above it, a rudder and diving planes at the stern and inclined
/// planes either side of the bow. Its beam is 0.15, as three metres to twenty.
/// The screw, the glowing ports and the lantern's glass are placed with it.
pub const SUB_RADIUS: f32 = 0.075;
/// Where on the submarine the lantern's lens is, and its screw's hub.
pub const SUB_LANTERN: [f32; 3] = [0.205, SUB_RADIUS + 0.044, 0.0];
pub const SUB_SCREW: [f32; 3] = [-0.488, 0.0, 0.0];

/// A moray, or with `gulper` the abyss's gulper eel: from the tail (-1) to
/// the snout (+1), so instances scale by half a length. `aux.x` runs along
/// the body for the swimming wave, which an eel carries down its whole length.
fn eel(gulper: bool) -> Mesh {
    let mut m = loft(
        -1.0,
        1.0,
        24,
        8,
        move |x| {
            let t = (x + 1.0) / 2.0;
            if gulper {
                // A thread of a body, then the head swelling into the mouth's
                // pouch over the front fifth.
                let pouch = smooth(0.70, 0.92, t) * (1.0 - smooth(0.96, 1.0, t));
                let h = 0.012 + 0.020 * t + 0.13 * pouch;
                (0.03 * pouch, h, h * 1.2, h * 0.75)
            } else {
                // Even along its length, tapering only at the tail's end and
                // rounding off at the snout; the fin is a ridge on the back.
                let h = 0.070 * smooth(0.0, 0.35, t).sqrt() * (1.0 - 0.35 * smooth(0.90, 1.0, t))
                    + 0.006;
                (0.0, h * 1.25, h, h * 0.55)
            }
        },
        move |x, up| {
            if gulper {
                [0.55, 0.55, 0.6]
            } else {
                // Mottled: dark blotches on the paler ground, a pale throat.
                let blot = ((x * 23.0).sin() * (up * 7.0 + x * 9.0).cos()).abs();
                let v = if up < -0.4 {
                    1.5
                } else if blot > 0.6 {
                    0.55
                } else {
                    1.0
                };
                [v, v, v * 0.8]
            }
        },
    );
    if gulper {
        // The lit tip of the tail, which the shader's glow lifts.
        m.append(
            sphere_with(1, |_| 0.025, |_| [6.0, 3.0, 4.5]).map(|p| [p[0] - 1.0, p[1], p[2]], |n| n),
        );
    }
    m.with_aux(|p| [p[0], 0.0])
}

/// A stingray's disc, from its tail's root (-0.3) to the snout (+0.3) and as
/// wide, its rim thin; a whip of a tail behind with a fold of fin. The
/// wings' undulation is `anim::FLUKE` by the distance from the body (`aux`),
/// as the manta's.
fn ray() -> Mesh {
    let mut m = loft(
        -0.30,
        0.30,
        14,
        18,
        |x| {
            let t = (x + 0.30) / 0.60;
            // Round, the widest a little ahead of the middle.
            let span = (1.0 - ((x - 0.03) / 0.33).powi(2)).max(0.0).sqrt() * 0.30;
            let thick = 0.040 * (t * PI).sin().powf(0.6) + 0.003;
            (0.0, thick, thick * 0.4, span.max(0.02))
        },
        // Sand-coloured above, as a ray that lies on the sand is.
        countershade(1.6, 2.6),
    )
    .map(
        |p| {
            [
                p[0],
                p[1] * (1.0 - 0.75 * smooth(0.08, 0.30, p[2].abs())),
                p[2],
            ]
        },
        |n| n,
    )
    .smooth();
    let tail = lathe(
        &[(0.0, 0.0), (0.016, 0.0), (0.003, 0.50), (0.0, 0.52)],
        5,
        |_, _| 1.0,
        |_, _| [0.5; 3],
        |_| [0.0; 2],
    )
    .map(|p| [-0.27 - p[1], p[0], p[2]], |n| [-n[1], n[0], n[2]]);
    m.append(tail);
    m.with_aux(|p| {
        [
            1.0 - 2.0 * ((p[2].abs() - 0.06) / 0.24).clamp(0.0, 1.0),
            0.0,
        ]
    })
}

/// A crab, standing: its shell's centre over the origin, a unit across the
/// legs' span, feet at y = 0, facing +x. `aux.x` is how far out along a leg a
/// vertex is, for `anim::WRITHE`'s scuttle, which moves the feet and leaves
/// the shell still.
fn crab() -> Mesh {
    let mut m = sphere_with(
        2,
        |p| 1.0 + 0.08 * (p[2] * 9.0).cos() * p[1].max(0.0),
        |p| {
            if p[1] < -0.2 {
                [1.6, 1.4, 1.2]
            } else {
                [1.0; 3]
            }
        },
    )
    .scaled([0.26, 0.10, 0.34])
    .map(|p| [p[0], p[1] + 0.18, p[2]], |n| n);
    for side in [-1.0f32, 1.0] {
        for leg in 0..4 {
            let x = 0.12 - 0.09 * leg as f32;
            let root = [x, 0.17, side * 0.28];
            let knee = [x * 1.4 - 0.03, 0.30, side * 0.52];
            let foot = [x * 1.7 - 0.06, 0.0, side * 0.62];
            m.append(rod(root, knee, 0.030, 0.024, [0.9; 3]));
            m.append(rod(knee, foot, 0.024, 0.008, [0.9; 3]));
        }
        // A claw held forward: an arm, and the pincer's palm and finger.
        let elbow = [0.30, 0.20, side * 0.30];
        m.append(rod([0.16, 0.17, side * 0.18], elbow, 0.03, 0.035, [1.0; 3]));
        m.append(rod(
            elbow,
            [0.46, 0.16, side * 0.16],
            0.06,
            0.02,
            [1.2, 1.1, 1.0],
        ));
        m.append(rod(
            [0.36, 0.13, side * 0.24],
            [0.47, 0.10, side * 0.13],
            0.025,
            0.008,
            [1.6, 1.5, 1.4],
        ));
    }
    m.with_aux(|p| {
        [
            ((p[2].abs() - 0.30) / 0.32).clamp(0.0, 1.0) * (1.0 - p[1] * 2.0).max(0.2),
            0.0,
        ]
    })
}

/// A spiny lobster, from its tail fan (-0.5) to its eyes (+0.25), the
/// antennae reaching on ahead of them; on its legs, feet at y = 0. `aux.x`
/// is how far out along a leg or feeler a vertex is (`anim::WRITHE`).
fn lobster() -> Mesh {
    let mut m = loft(
        -0.48,
        0.26,
        16,
        8,
        |x| {
            let t = (x + 0.48) / 0.74;
            // The tail's segments as ripples in its height.
            let seg = if x < -0.05 {
                0.010 * (x * 60.0).cos().abs()
            } else {
                0.0
            };
            let h = 0.075 * (t * PI).sin().powf(0.5) + 0.010 + seg;
            (0.13, h, h * 0.7, h * 0.95)
        },
        |x, up| {
            // Banded: pale spots on the dark shell.
            let spot = ((x * 40.0).sin() * (up * 6.0).cos()).abs();
            let v = if up < -0.3 {
                1.4
            } else if spot > 0.8 {
                1.8
            } else {
                0.9
            };
            [v, v * 0.9, v * 0.8]
        },
    );
    let fan = extrude(
        &[[-0.46, 0.0], [-0.58, 0.10], [-0.62, 0.0], [-0.58, -0.10]],
        0.012,
        [1.0; 3],
    )
    .laid_flat()
    .map(|p| [p[0], p[1] + 0.12, p[2]], |n| n);
    m.append(fan);
    for side in [-1.0f32, 1.0] {
        // The great spiny antennae, swept forward and out, then back.
        let base = [0.24, 0.17, side * 0.04];
        let mid = [0.55, 0.26, side * 0.20];
        m.append(rod(base, mid, 0.018, 0.010, [1.1; 3]));
        m.append(rod(mid, [0.70, 0.18, side * 0.45], 0.010, 0.003, [1.1; 3]));
        for leg in 0..4 {
            let x = 0.16 - 0.07 * leg as f32;
            let knee = [x + 0.02, 0.16, side * 0.15];
            m.append(rod([x, 0.10, side * 0.05], knee, 0.012, 0.010, [0.9; 3]));
            m.append(rod(
                knee,
                [x + 0.04, 0.0, side * 0.21],
                0.010,
                0.004,
                [0.9; 3],
            ));
        }
    }
    m.with_aux(|p| [((p[2].abs() - 0.06) / 0.30).clamp(0.0, 1.0), 0.0])
}

/// A seal, or with `lion` a sea lion: from the hind flippers (-0.5) to the
/// snout (+0.45), so instances scale by about half a length. `aux.x` along
/// the body for `anim::FLUKE`, which beats the hind flippers up and down.
fn seal(lion: bool) -> Mesh {
    let mut m = loft(
        -0.42,
        0.45,
        18,
        12,
        move |x| {
            let t = (x + 0.42) / 0.87;
            let girth = if lion { 0.075 } else { 0.095 };
            let mut h = girth * (t * PI).sin().powf(if lion { 0.7 } else { 0.5 }) + 0.010;
            // The neck pinches in behind the head.
            let neck = (-((x - 0.30) / 0.06).powi(2)).exp();
            h *= 1.0 - 0.25 * neck;
            if lion && x > 0.38 {
                h = h.min(0.030); // the pointed muzzle
            }
            (0.0, h, h * 0.9, h * 0.95)
        },
        move |x, up| {
            if lion {
                countershade(0.7, 1.3)(x, up)
            } else {
                // Grey, spotted on the back, paler beneath.
                let spot = ((x * 31.0).sin() * (up * 11.0).cos()).abs() > 0.85;
                let v = if up < -0.2 {
                    1.6
                } else if spot {
                    0.55
                } else {
                    1.0
                };
                [v, v, v * 1.02]
            }
        },
    );
    let hind = extrude(
        &[[-0.38, 0.0], [-0.52, 0.09], [-0.47, 0.0], [-0.52, -0.09]],
        0.010,
        [0.8; 3],
    )
    .laid_flat();
    let fore = if lion {
        extrude(
            &[[0.18, -0.04], [0.08, -0.05], [-0.02, -0.24]],
            0.009,
            [0.8; 3],
        )
    } else {
        extrude(
            &[[0.16, -0.06], [0.10, -0.07], [0.08, -0.15]],
            0.010,
            [0.9; 3],
        )
    };
    let left = fore.clone().map(|p| [p[0], p[1], p[2] + 0.07], |n| n);
    let right = fore.map(|p| [p[0], p[1], p[2] - 0.07], |n| n);
    for part in [hind, left, right] {
        m.append(part);
    }
    m.with_aux(|p| [p[0] * 2.0, 0.0])
}

/// A draped figure standing on y = 0, a unit tall, facing +x: a fluted
/// chiton to the feet, the chest and shoulders, one arm raised as if it once
/// held a spear, the other down at its side; with `head`, its head, else a
/// broken neck (the fallen colossus, whose head lies apart as
/// [`Model::Head`]).
fn statue(head: bool) -> Mesh {
    // The folds of the drapery: deep at the hem, fading up the body.
    let folds = |y: f32, a: f32| 1.0 + 0.10 * (a * 9.0).sin() * (1.0 - y / 0.55).max(0.0);
    // The folds' shadows, and the sea's growth crusting the drapery from
    // the hem up, greener and darker the lower it is.
    let shade = |y: f32, a: f32| {
        let v = 0.92 + 0.08 * (a * 9.0).sin() * (1.0 - y / 0.55).max(0.0);
        let crust =
            (1.0 - y / 0.45).clamp(0.0, 1.0) * (0.6 + 0.4 * (a * 5.0 + y * 31.0).sin().abs());
        [
            v * (1.0 - 0.45 * crust),
            v * (1.0 - 0.32 * crust),
            v * (1.0 - 0.42 * crust),
        ]
    };
    let mut m = lathe(
        &[
            (0.0, 0.0),
            (0.13, 0.0),
            (0.12, 0.10),
            (0.10, 0.30),
            (0.095, 0.48),
            (0.10, 0.56),
            (0.125, 0.70),
            (0.115, 0.76),
            (0.05, 0.80),
            (0.04, 0.83),
            (0.0, 0.83),
        ],
        16,
        folds,
        shade,
        |y| [0.0, y],
    )
    .map(
        // Broader across the shoulders than through the chest.
        |p| {
            [
                p[0] * 0.72,
                p[1],
                p[2] * (1.0 + 0.25 * smooth(0.55, 0.76, p[1])),
            ]
        },
        |n| n,
    )
    .smooth();
    if head {
        m.append(
            sphere_with(
                2,
                |p| 1.0 + 0.12 * p[0].max(0.0).powi(4),
                |p| {
                    // Hair, bound up, a shade darker than the face.
                    if p[1] > 0.2 || p[0] < -0.3 {
                        [0.85; 3]
                    } else {
                        [1.0; 3]
                    }
                },
            )
            .scaled([0.062, 0.075, 0.058])
            .map(|p| [p[0] + 0.005, p[1] + 0.895, p[2]], |n| n),
        );
    }
    // The himation: a fold of cloak across the chest from the left shoulder.
    m.append(rod(
        [0.04, 0.77, -0.11],
        [0.06, 0.55, 0.10],
        0.035,
        0.03,
        [0.9; 3],
    ));
    // The raised arm, bent at the elbow, and the one hanging down.
    m.append(rod(
        [0.0, 0.75, 0.10],
        [0.03, 0.66, 0.20],
        0.035,
        0.03,
        [1.0; 3],
    ));
    m.append(rod(
        [0.03, 0.66, 0.20],
        [0.06, 0.95, 0.22],
        0.03,
        0.022,
        [1.0; 3],
    ));
    m.append(rod(
        [0.0, 0.75, -0.10],
        [0.01, 0.50, -0.14],
        0.035,
        0.026,
        [1.0; 3],
    ));
    m
}

/// Imported models (assets/models/CREDITS.md, rebuilt by deploy/models.sh):
/// scans of the SMK's public-domain casts, reduced offline to 3,000
/// triangles, and Poly Haven's bronzes, their textures baked into the
/// vertices' colours.
const SOPHOCLES: &str = include_str!("../../assets/models/sophocles.obj");
const BELVEDERE_TORSO: &str = include_str!("../../assets/models/belvedere-torso.obj");
const BEARDED_HEAD: &str = include_str!("../../assets/models/bearded-head.obj");
const BRONZE_SHARK: &str = include_str!("../../assets/models/bronze-shark.obj");
const BRONZE_RAY: &str = include_str!("../../assets/models/bronze-ray.obj");
const BRONZE_WHALE: &str = include_str!("../../assets/models/bronze-whale.obj");
const TREASURE_CHEST: &str = include_str!("../../assets/models/treasure-chest.obj");
const BARREL: &str = include_str!("../../assets/models/barrel.obj");
const WRECK_FLUYT: &str = include_str!("../../assets/models/wreck-fluyt.obj");
const WRECK_GALLEON: &str = include_str!("../../assets/models/wreck-galleon.obj");
const WRECK_PINAS: &str = include_str!("../../assets/models/wreck-pinas.obj");
const FORT_WALL: &str = include_str!("../../assets/models/fort-wall.obj");
const FORT_TOWER: &str = include_str!("../../assets/models/fort-tower.obj");
const FORT_GATE: &str = include_str!("../../assets/models/fort-gate.obj");
const FORT_END: &str = include_str!("../../assets/models/fort-end.obj");
const CANNON: &str = include_str!("../../assets/models/cannon.obj");

/// What a still import with no procedural model is fitted to: a unit tall
/// on y = 0, centred on the axis, nothing animated.
fn plinth_post() -> Mesh {
    let mut m = Mesh::default();
    m.vertex([0.0; 3], [1.0; 3], [0.0; 2]);
    m.vertex([0.0, 1.0, 0.0], [1.0; 3], [0.0; 2]);
    m
}

/// What an import is fitted to when it keeps its own size: as long and
/// tall as the file, lifted to stand on y = 0.
fn upright(obj: &str) -> Mesh {
    let (lo, hi) = obj
        .lines()
        .filter_map(|l| l.strip_prefix("v "))
        .filter_map(|l| l.split_whitespace().nth(1)?.parse::<f32>().ok())
        .fold((f32::MAX, f32::MIN), |(lo, hi), y| (lo.min(y), hi.max(y)));
    let mut m = Mesh::default();
    m.vertex([0.0; 3], [1.0; 3], [0.0; 2]);
    m.vertex([0.0, hi - lo, 0.0], [1.0; 3], [0.0; 2]);
    m
}

/// An import's colours as the years under water leave them: greyed and
/// darkened, and silt lying on whatever faces up, patchy.
fn drowned(mut m: Mesh) -> Mesh {
    for (i, v) in m.vertices.iter_mut().enumerate() {
        let c = v.colour;
        let grey = 0.3 * c[0] + 0.5 * c[1] + 0.2 * c[2];
        let worn = [0, 1, 2].map(|k| (c[k] * 0.55 + grey * 0.45) * 0.85);
        let up = smooth(0.45, 0.85, v.normal[1]) * (0.55 + 0.45 * jitter(i as u32, 91));
        let silt = [0.62, 0.58, 0.50];
        v.colour = [0, 1, 2].map(|k| worn[k] + (silt[k] - worn[k]) * up);
    }
    m
}

/// A ship's hull from `obj` worn to a wreck: breached where `holes` say
/// (`[x, y, side, radius]`, the side +1 or -1 in z: a ragged black gap
/// laid over the planking, the wood round it darkened, since cutting the
/// reduced hull's few large faces leaves no outline worth its triangles),
/// her paint and wood greyed and darkened by the years under water, and
/// silt lying on whatever faces up, decks and wales.
fn wreck(obj: &str, holes: &[[f32; 4]]) -> Mesh {
    let m = cast_creased(obj, upright(obj), 0.6);
    // A breach's ragged edge, in its radius, at angle `a` (9 jagged
    // points round it, wandering in and out by a third).
    let ragged = |k: usize, a: f32| {
        let a = a / TAU * 9.0 + 9.0;
        let (i, t) = (a.floor() as u32 % 9, a.fract());
        let at = |i: u32| 0.7 + 0.6 * jitter(i + 16 * k as u32, 93);
        at(i) + (at((i + 1) % 9) - at(i)) * t
    };
    // How far out of the nearest breach a point lies, in its radius.
    let near = |p: [f32; 3]| {
        holes
            .iter()
            .enumerate()
            .map(|(k, &[x, y, side, r])| {
                if p[2] * side <= 0.0 {
                    return f32::MAX;
                }
                let (dx, dy) = (p[0] - x, p[1] - y);
                (dx * dx + dy * dy).sqrt() / (r * ragged(k, dy.atan2(dx)))
            })
            .fold(f32::MAX, f32::min)
    };
    let mut m = drowned(m);
    for v in &mut m.vertices {
        let burnt = 1.0 - 0.5 * (1.0 - (near(v.pos) - 1.0) / 0.8).clamp(0.0, 1.0);
        v.colour = v.colour.map(|c| c * burnt);
    }
    // The gaps: a fan just proud of the hull's side, following its curve.
    let hull: Vec<[f32; 3]> = m.vertices.iter().map(|v| v.pos).collect();
    for (k, &[x, y, side, r]) in holes.iter().enumerate() {
        let skin = |px: f32, py: f32| {
            hull.iter()
                .filter(|p| (p[0] - px).abs() < 0.03 && (p[1] - py).abs() < 0.03)
                .map(|p| p[2] * side)
                .fold(0.0f32, f32::max)
                + 0.004
        };
        let normal = [0.0, 0.0, side];
        let dark = [0.04, 0.045, 0.05];
        let centre = m.vertex([x, y, side * skin(x, y)], dark, [0.0; 2]);
        let ring: Vec<u32> = (0..18)
            .map(|i| {
                let a = i as f32 / 18.0 * TAU;
                let e = r * ragged(k, a);
                // Kept off the bilge's turn, where a flat gap would stand out.
                let (px, py) = (x + a.cos() * e, (y + a.sin() * e).max(0.07));
                m.vertex([px, py, side * skin(px, py)], dark, [0.0; 2])
            })
            .collect();
        for v in &mut m.vertices[centre as usize..] {
            v.normal = normal;
        }
        for i in 0..18 {
            m.tri(centre, ring[i], ring[(i + 1) % 18]);
        }
    }
    m
}

/// The scanned cast `obj` in the place of `like`, the procedural model it
/// replaces: as tall and centred as it, each vertex taking the `aux` of
/// `like`'s nearest so the LODs and sway work unchanged, the marble (or
/// the file's own colours, `v x y z r g b`) crusted with the sea's growth
/// from the foot up.
fn cast(obj: &str, like: Mesh) -> Mesh {
    cast_with(obj, like, None)
}

/// [`cast`] for a made thing (a chest, a hull, a wall): its normals bend
/// only across edges gentler than `crease` radians, so planks, corners and
/// bands keep their hard edges instead of the smooth shading of a statue.
fn cast_creased(obj: &str, like: Mesh, crease: f32) -> Mesh {
    cast_with(obj, like, Some(crease))
}

fn cast_with(obj: &str, like: Mesh, crease: Option<f32>) -> Mesh {
    let mut pos = vec![];
    let mut own = vec![];
    let mut faces = vec![];
    for line in obj.lines() {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("v") => {
                let v: Vec<f32> = words.map(|w| w.parse().unwrap_or(0.0)).collect();
                // The files keep their source's handedness: z flips back.
                pos.push(Vec3::new(v[0], v[1], -v[2]));
                own.push(if v.len() >= 6 {
                    [v[3], v[4], v[5]]
                } else {
                    [1.0; 3]
                });
            }
            Some("f") => faces.extend(words.map(|w| w.parse::<u32>().unwrap_or(1) - 1)),
            _ => {}
        }
    }
    // The coarser levels (`Built::of`) keep a quarter of the triangles a
    // step, clustered (meshoptimizer's sloppy simplifier keeps the volume
    // of thin parts, such as a chest's panels, that edge collapses lose), so
    // a far scan costs what it shows.
    let step = COARSER.get();
    if step > 0 {
        let flat: Vec<[f32; 3]> = pos.iter().map(|p| p.to_array()).collect();
        let adapter =
            meshopt::VertexDataAdapter::new(bytemuck::cast_slice(&flat), 12, 0).expect("positions");
        let want = (faces.len() >> (2 * step)).max(3 * 96);
        let mut error = 0.0;
        faces = meshopt::simplify_sloppy(&faces, &adapter, want, 1.0, Some(&mut error));
        CAST_ERROR.set(error * meshopt::simplify_scale(&adapter));
    }
    let bounds = |p: &mut dyn Iterator<Item = Vec3>| {
        p.fold((Vec3::MAX, Vec3::MIN), |(lo, hi), q| (lo.min(q), hi.max(q)))
    };
    let (lo, hi) = bounds(&mut pos.iter().copied());
    let (want_lo, want_hi) = bounds(&mut like.vertices.iter().map(|v| Vec3::from_array(v.pos)));
    let k = (want_hi[1] - want_lo[1]) / (hi[1] - lo[1]);
    if step > 0 {
        CAST_ERROR.set(CAST_ERROR.get() * k);
    }
    let (centre, want) = ((lo + hi) * 0.5, (want_lo + want_hi) * 0.5);
    let mut out = Mesh::default();
    for (p, own) in pos.into_iter().zip(own) {
        let p = want + (p - centre) * k;
        let aux = like
            .vertices
            .iter()
            .min_by(|a, b| {
                let d = |v: &Vertex| Vec3::from_array(v.pos).distance_squared(p);
                d(a).total_cmp(&d(b))
            })
            .map_or([0.0; 2], |v| v.aux);
        let y = (p[1] - want_lo[1]) / (want_hi[1] - want_lo[1]);
        let crust =
            (1.0 - y / 0.4).clamp(0.0, 1.0) * (0.6 + 0.4 * (p[0] * 37.0 + y * 29.0).sin().abs());
        let colour = [1.0 - 0.45 * crust, 1.0 - 0.32 * crust, 1.0 - 0.42 * crust];
        out.vertex(p.to_array(), [0, 1, 2].map(|c| colour[c] * own[c]), aux);
    }
    out.indices = faces;
    let mut out = match crease {
        Some(angle) => out.creased(angle),
        None => out.smooth(),
    };
    // A vertex the reduction left only on collapsed faces: outward.
    for v in &mut out.vertices {
        if v.normal == [0.0; 3] {
            v.normal = (Vec3::from_array(v.pos) - Vec3::new(want[0], v.pos[1], want[2]))
                .try_normalize()
                .unwrap_or(Vec3::Y)
                .to_array();
        }
    }
    out
}

/// A colossal head, the fallen colossus's: a unit across, its face to +x,
/// a straight nose, heavy brows, curled hair bound with a fillet.
fn colossal_head() -> Mesh {
    sphere_with(
        3,
        |p| {
            let face = p[0].max(0.0);
            let nose = if p[1].abs() < 0.25 && p[2].abs() < 0.12 && p[1] > -0.15 {
                0.14 * face.powi(3)
            } else {
                0.0
            };
            let brow = 0.05 * face * (-((p[1] - 0.22) / 0.06).powi(2)).exp();
            let curls = if p[1] > 0.3 || p[0] < -0.2 {
                0.05 + 0.03 * (p[0] * 23.0).sin() * (p[2] * 19.0).sin()
            } else {
                0.0
            };
            let chin = 1.0 - 0.15 * (-p[1]).max(0.0) * (1.0 - face);
            (1.0 + nose + brow + curls) * chin
        },
        |p| {
            if p[1] > 0.3 || p[0] < -0.2 {
                [0.86; 3]
            } else {
                [1.0; 3]
            }
        },
    )
    .scaled([0.5, 0.62, 0.45])
}

/// A storage amphora standing on its point, a unit tall: the ovoid body,
/// the narrow neck and lip, two handles from neck to shoulder.
fn amphora() -> Mesh {
    let mut m = lathe(
        &[
            (0.0, 0.0),
            (0.05, 0.02),
            (0.12, 0.12),
            (0.24, 0.35),
            (0.27, 0.55),
            (0.22, 0.72),
            (0.09, 0.80),
            (0.07, 0.94),
            (0.10, 0.97),
            (0.09, 1.0),
            (0.0, 0.99),
        ],
        12,
        |_, _| 1.0,
        |y, _| if y > 0.78 { [1.1; 3] } else { [1.0; 3] },
        |y| [0.0, y],
    );
    for side in [-1.0f32, 1.0] {
        m.append(rod(
            [0.0, 0.90, side * 0.07],
            [0.0, 0.93, side * 0.17],
            0.018,
            0.018,
            [1.0; 3],
        ));
        m.append(rod(
            [0.0, 0.93, side * 0.17],
            [0.0, 0.70, side * 0.21],
            0.018,
            0.018,
            [1.0; 3],
        ));
    }
    m
}

/// A trireme on the bottom, from her stern (-1) to the ram (+1): a long,
/// shallow hull, the bronze ram at the waterline, the stern sweeping up into
/// its curl, the outrigger along each side and a few oars still in their
/// ports. Vertex colour 2 marks the bronze (the instance tints it).
fn trireme() -> Mesh {
    let mut m = loft(
        -1.0,
        0.92,
        24,
        10,
        |x| {
            let t = (x + 1.0) / 1.92;
            let beam = 0.11 * (t * PI).sin().powf(0.45) + 0.01;
            // The stern rises out of the water, the bow stays low.
            let sheer = 0.05 * smooth(0.7, 0.0, t);
            (sheer, beam * 0.55 + sheer * 0.3, beam * 0.75, beam)
        },
        |_, up| if up > 0.6 { [0.8, 0.75, 0.7] } else { [1.0; 3] },
    );
    // The ram: three fins of bronze round a point.
    m.append(
        lathe(
            &[(0.0, 0.0), (0.04, 0.0), (0.02, 0.16), (0.0, 0.18)],
            6,
            |_, _| 1.0,
            |_, _| [2.2, 1.6, 0.9],
            |_| [0.0; 2],
        )
        .map(|p| [0.88 + p[1], p[0] - 0.05, p[2]], |n| [n[1], n[0], n[2]]),
    );
    // The stern's curl.
    m.append(rod(
        [-0.95, 0.05, 0.0],
        [-1.05, 0.22, 0.0],
        0.025,
        0.015,
        [0.9; 3],
    ));
    m.append(rod(
        [-1.05, 0.22, 0.0],
        [-0.98, 0.30, 0.0],
        0.015,
        0.008,
        [0.9; 3],
    ));
    for side in [-1.0f32, 1.0] {
        // The outrigger, and oars at odd angles.
        m.append(rod(
            [-0.7, 0.07, side * 0.12],
            [0.6, 0.07, side * 0.12],
            0.012,
            0.012,
            [0.85; 3],
        ));
        for k in 0..5 {
            let x = -0.5 + k as f32 * 0.25;
            let droop = 0.1 + 0.08 * ((k as f32 * 2.3 + side).sin());
            m.append(rod(
                [x, 0.07, side * 0.12],
                [x - 0.1, 0.07 - droop, side * 0.45],
                0.008,
                0.006,
                [0.8; 3],
            ));
        }
    }
    m
}

/// One bay of an aqueduct, a unit long along x and a unit tall: two piers,
/// a round arch of voussoirs between them, and the channel along its top.
fn aqueduct() -> Mesh {
    let stone = [1.0; 3];
    let mut m = Mesh::default();
    for side in [-1.0f32, 1.0] {
        m.append(block([0.10, 0.32, 0.09], [side * 0.40, 0.32, 0.0], stone));
    }
    let n = fewer(9, 5);
    for k in 0..n {
        let a = PI * (k as f32 + 0.5) / n as f32;
        let (s, c) = a.sin_cos();
        let (r, y0) = (0.33, 0.62);
        let stone = block([0.035, 0.07, 0.09], [0.0, 0.0, 0.0], [0.95; 3]).map(
            move |p| {
                [
                    c * (r + p[1]) - s * p[0],
                    y0 + s * (r + p[1]) + c * p[0],
                    p[2],
                ]
            },
            move |q| [c * q[1] - s * q[0], s * q[1] + c * q[0], q[2]],
        );
        m.append(stone);
    }
    // The spandrels and the channel on top.
    m.append(block([0.5, 0.06, 0.09], [0.0, 0.96, 0.0], stone));
    m.append(block([0.5, 0.02, 0.06], [0.0, 1.03, 0.07], [0.8; 3]));
    m.append(block([0.5, 0.02, 0.06], [0.0, 1.03, -0.07], [0.8; 3]));
    m
}

/// An inscribed stele: a slab a unit tall with a gabled top, the lines of its
/// inscription cut into its face (+x) as darker bands, on a low base.
fn stele() -> Mesh {
    let mut m = extrude(
        &[
            [-0.22, 0.0],
            [0.22, 0.0],
            [0.20, 0.90],
            [0.0, 1.0],
            [-0.20, 0.90],
        ],
        0.08,
        [1.0; 3],
    )
    .map(|p| [p[2], p[1], p[0]], |n| [n[2], n[1], n[0]]);
    for line in 0..9 {
        let y = 0.25 + line as f32 * 0.065;
        m.append(block([0.004, 0.012, 0.15], [0.041, y, 0.0], [0.45; 3]));
    }
    m.append(block([0.09, 0.04, 0.27], [0.0, 0.04, 0.0], [0.9; 3]));
    m
}

/// A mosaic floor, two units square on y = 0 and a little thick: tesserae in
/// a meander border round a field of waves and a rosette of dolphins' blue
/// and ochre, each tile its own colour (the instance's colour washes it).
fn mosaic() -> Mesh {
    let n = 16usize;
    let mut m = Mesh::default();
    let cell = 2.0 / n as f32;
    let palette = [
        [1.0, 0.95, 0.85],
        [0.25, 0.32, 0.55],
        [0.80, 0.52, 0.25],
        [0.55, 0.20, 0.15],
        [0.35, 0.55, 0.60],
    ];
    for i in 0..n {
        for j in 0..n {
            let (u, v) = (i as i32, j as i32);
            let edge = u.min(v).min(n as i32 - 1 - u).min(n as i32 - 1 - v);
            let pick = if edge == 0 {
                3
            } else if edge == 1 {
                // The meander: a key pattern round the border.
                if (u + v) % 4 < 2 { 0 } else { 1 }
            } else {
                let (x, z) = (u as f32 - 7.5, v as f32 - 7.5);
                let r = (x * x + z * z).sqrt();
                let a = z.atan2(x);
                if r < 2.0 {
                    2
                } else if r < 5.0 && (a * 4.0 + r).sin() > 0.3 {
                    4
                } else if ((x + z) * 0.9).sin() > 0.6 {
                    1
                } else {
                    0
                }
            };
            let c = palette[pick];
            let jit = 0.92 + 0.16 * jitter((i * n + j) as u32, 5);
            let c = [c[0] * jit, c[1] * jit, c[2] * jit];
            let (x0, z0) = (-1.0 + i as f32 * cell, -1.0 + j as f32 * cell);
            let g = cell * 0.06;
            let a = m.vertex([x0 + g, 0.04, z0 + g], c, [0.0; 2]);
            let b = m.vertex([x0 + g, 0.04, z0 + cell - g], c, [0.0; 2]);
            let d = m.vertex([x0 + cell - g, 0.04, z0 + cell - g], c, [0.0; 2]);
            let e = m.vertex([x0 + cell - g, 0.04, z0 + g], c, [0.0; 2]);
            m.quad(a, b, d, e);
        }
    }
    for v in &mut m.vertices {
        v.normal = [0.0, 1.0, 0.0];
    }
    // The bed the tesserae are set in.
    m.append(block([1.0, 0.02, 1.0], [0.0, 0.015, 0.0], [0.45; 3]));
    m
}

/// The harbour's lighthouse, broken off: a tapering round tower a unit tall
/// on a square base, its gallery's corbels at three quarters, the masonry
/// coursed, its top ragged where the lantern fell.
fn lighthouse() -> Mesh {
    let mut m = lathe(
        &[
            (0.30, 0.0),
            (0.26, 0.15),
            (0.22, 0.70),
            (0.27, 0.74),
            (0.27, 0.78),
            (0.20, 0.79),
            (0.19, 1.0),
            (0.0, 1.0),
        ],
        14,
        |y, a| {
            if y > 0.95 {
                1.0 - 0.25 * (a * 3.0).sin().max(0.0)
            } else {
                1.0
            }
        },
        |y, _| {
            let course = ((y * 28.0).fract() < 0.1) as u8 as f32;
            let v = 1.0 - 0.18 * course;
            [v, v, v * 0.96]
        },
        |y| [0.0, y],
    );
    m.append(block([0.36, 0.06, 0.36], [0.0, 0.03, 0.0], [0.9; 3]));
    m
}

fn submarine() -> Mesh {
    const R: f32 = SUB_RADIUS;
    let ogive = |t: f32| 1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(2);
    let mut m = loft(
        -0.47,
        0.50,
        40,
        16,
        move |x| {
            let r = if x < -0.20 {
                0.010 + (R - 0.010) * ogive((x + 0.47) / 0.27)
            } else if x < 0.20 {
                R
            } else if x < 0.42 {
                R - (R - 0.014) * ((x - 0.20) / 0.22).powf(1.5)
            } else {
                // The spur: a ram of steel, drawn to a point.
                0.014 * (1.0 - (x - 0.42) / 0.08).max(0.08)
            };
            (0.0, r, r, r)
        },
        // Darker below, where no light falls and the weed grows.
        |_, up| {
            let v = 0.82 + 0.18 * up;
            [v, v * 0.98, v * 0.95]
        },
    );
    let dark = [0.55; 3];
    // The platform along the back, a plank deck on the plating.
    m.append(extrude(
        &[
            [-0.22, R - 0.012],
            [0.26, R - 0.012],
            [0.26, R + 0.005],
            [-0.22, R + 0.005],
        ],
        0.050,
        [0.70, 0.62, 0.52],
    ));
    // The pilot's cage, its lenticular glass placed with the ports.
    m.append(extrude(
        &[
            [0.15, R - 0.005],
            [0.25, R - 0.005],
            [0.245, R + 0.022],
            [0.225, R + 0.032],
            [0.16, R + 0.032],
        ],
        0.036,
        [0.75; 3],
    ));
    // The lantern's housing, above the cage and behind its glass.
    m.append(extrude(
        &[
            [0.17, R + 0.03],
            [0.205, R + 0.03],
            [0.205, R + 0.058],
            [0.185, R + 0.062],
            [0.17, R + 0.055],
        ],
        0.026,
        dark,
    ));
    // The rudder above and below the shaft, forward of the screw.
    for up in [1.0f32, -1.0] {
        m.append(
            extrude(
                &[
                    [-0.465, 0.004],
                    [-0.40, 0.004],
                    [-0.425, 0.068],
                    [-0.465, 0.075],
                ],
                0.006,
                dark,
            )
            .map(
                move |p| [p[0], p[1] * up, p[2] * up],
                move |n| [n[0], n[1] * up, n[2] * up],
            ),
        );
    }
    // Diving planes at the stern and inclined planes at the bow, either side.
    for side in [1.0f32, -1.0] {
        let fin = |poly: &[[f32; 2]], root: f32| {
            extrude(poly, 0.006, dark).map(
                // Turned flat, about x: a rotation, so it stays wound outward.
                move |p| [p[0], -p[2] * side, p[1] * side + root * side],
                move |n| [n[0], -n[2] * side, n[1] * side],
            )
        };
        m.append(fin(
            &[[-0.462, 0.0], [-0.405, 0.0], [-0.43, 0.06], [-0.465, 0.065]],
            0.004,
        ));
        m.append(fin(
            &[[0.20, 0.0], [0.27, 0.0], [0.255, 0.045], [0.22, 0.05]],
            R * 0.85,
        ));
    }
    m.with_aux(|p| [p[0] * 2.0, 0.0])
}

/// The submarine's screw, a unit in radius about x: four broad blades,
/// pitched, on a hub. It turns as the instance is rolled.
fn screw() -> Mesh {
    let mut m = loft(
        -0.30,
        0.30,
        6,
        10,
        |x| {
            let r = 0.18 * (1.0 - (x / 0.30).powi(4)).max(0.0).sqrt() + 0.02;
            (0.0, r, r, r)
        },
        |_, _| [0.8; 3],
    );
    let blade = [
        [-0.10, 0.10],
        [0.12, 0.10],
        [0.32, 0.55],
        [0.22, 0.92],
        [-0.02, 1.0],
        [-0.22, 0.72],
    ];
    let pitch: f32 = 0.65;
    for k in 0..4 {
        let theta = k as f32 * TAU / 4.0;
        // Blade space is (across, out, through); turned about `out` by the
        // pitch, then set round the hub: rotations only, so it stays wound
        // outward.
        let (sp, cp) = pitch.sin_cos();
        let (st, ct) = theta.sin_cos();
        let turn = move |p: [f32; 3]| {
            let across = p[0] * cp - p[2] * sp;
            let through = p[0] * sp + p[2] * cp;
            [through, p[1] * ct + across * st, p[1] * st - across * ct]
        };
        m.append(extrude(&blade, 0.06, [1.0; 3]).map(turn, turn));
    }
    m
}

/// All models in one vertex and index buffer, with each model's range.
pub struct Library {
    pub vertices: Vec<Packed>,
    pub indices: Vec<u32>,
    /// Per model, its levels of detail, the full one first; as many as
    /// building it coarser makes a difference to.
    pub lods: Vec<Vec<Lod>>,
    /// Per model, whether it is sealed: its back faces are never seen.
    pub sealed: Vec<bool>,
    /// Per model, how far from its middle it reaches, in its own units;
    /// endless for one that streams in (`stream`).
    pub reach: Vec<f32>,
}

/// One level of detail of a model, in the library's buffers.
#[derive(Clone, Copy, Debug)]
pub struct Lod {
    pub first: u32,
    pub count: u32,
    pub base: i32,
    /// Vertices this level draws: what the vertex shader runs on.
    pub vertices: u32,
    /// How far its surface strays from the full model's, either way, in the
    /// model's own units.
    pub error: f32,
    /// How far its colours and normals stray from the full model's: see
    /// `Mesh::distance`.
    pub stray: f32,
    /// The longest edge of what it changed: how fine the colours and normals
    /// it carries there are.
    pub edge: f32,
    /// `error` and `edge` along each of the model's own axes: an instance
    /// stretched more one way than another (a mangrove to the water's depth)
    /// strays by these times its axes, often far less than the longest
    /// axis times `error` (`level_of`).
    pub reach: [f32; 3],
    pub span: [f32; 3],
    /// A city model's indices run part by part ([`city`]): how many indices
    /// each part takes, in the order of its constants. All zero for the
    /// rest, which are drawn in one piece.
    pub parts: [u32; city::PARTS],
}

/// Reorder a mesh with meshoptimizer: pack the vertices actually referenced,
/// in the order the GPU fetches them, then order triangles for the post-
/// transform cache. The geometry and its winding are unchanged.
fn optimized(mut mesh: Mesh) -> Mesh {
    if mesh.indices.is_empty() || mesh.vertices.is_empty() {
        return mesh;
    }
    let kept = meshopt::optimize_vertex_fetch_in_place(&mut mesh.indices, &mut mesh.vertices);
    mesh.vertices.truncate(kept);
    meshopt::optimize_vertex_cache_in_place(&mut mesh.indices, mesh.vertices.len());
    mesh
}

/// One model's levels of detail, built and measured: everything about it that
/// does not depend on the other models, so models can be built side by side.
struct Built {
    levels: Vec<Mesh>,
    sealed: bool,
    /// See [`Library::reach`].
    reach: f32,
    /// Per level, its [`Measure`] against the full one.
    measures: Vec<Measure>,
    /// Per level, a city model's indices per part.
    parts: Vec<[u32; city::PARTS]>,
}

impl Built {
    fn of(model: Model) -> Self {
        let _span = tracing::trace_span!("model", ?model).entered();
        // The museum's models are left empty: the renderer builds them as
        // the museum comes near ([`streamed`]).
        if model.is_streamed() {
            return Self {
                levels: vec![Mesh::default()],
                sealed: false,
                reach: f32::INFINITY,
                measures: vec![Measure::default()],
                parts: vec![[0; city::PARTS]],
            };
        }
        let mut levels: Vec<Mesh> = Vec::new();
        for step in 0..LODS as u32 {
            COARSER.set(step);
            let mesh = optimized(model.build());
            COARSER.set(0);
            if levels
                .last()
                .is_some_and(|l| l.vertices.len() == mesh.vertices.len())
            {
                break;
            }
            levels.push(mesh);
        }
        // Wound either way when built; the sealed ones are turned to face
        // out, the way back faces are culled. A model is sealed only if
        // every one of its levels is.
        let closed: Vec<_> = levels.iter().map(Mesh::closed).collect();
        for (mesh, closed) in levels.iter_mut().zip(&closed) {
            if *closed == Some(false) {
                for t in mesh.indices.as_chunks_mut::<3>().0 {
                    t.swap(1, 2);
                }
            }
        }
        // The city's triangles run part by part, each part its own range, so
        // each can be drawn with a shader that has only its own shading.
        let parts = levels
            .iter_mut()
            .map(|mesh| {
                if model.is_city() {
                    by_part(mesh)
                } else {
                    [0; city::PARTS]
                }
            })
            .collect();
        let measures = levels
            .iter()
            .map(|mesh| {
                let (error, stray, reach) = levels[0].distance(mesh);
                let (back, _, back_reach) = mesh.distance(&levels[0]);
                let (edge, span) = mesh.longest_new_edge(&levels[0]);
                Measure {
                    error: error.max(back),
                    stray,
                    edge,
                    reach: [0, 1, 2].map(|k| reach[k].max(back_reach[k])),
                    span,
                }
            })
            .collect();
        Self {
            sealed: closed.iter().all(Option::is_some),
            reach: levels
                .iter()
                .flat_map(|mesh| &mesh.vertices)
                .map(|v| v.pos.iter().map(|x| x * x).sum::<f32>().sqrt())
                .fold(0.0, f32::max),
            levels,
            measures,
            parts,
        }
    }
}

/// How far a level strays from its model's full detail (see [`Lod`]).
#[derive(Clone, Copy, Default)]
struct Measure {
    error: f32,
    stray: f32,
    edge: f32,
    reach: [f32; 3],
    span: [f32; 3],
}

/// Sort a city mesh's triangles by the part they belong to (the kind its
/// vertices carry in `aux.x`), keeping their order within a part, which
/// `optimized` made friendly to the vertex cache; the parts share no vertices.
/// Returns how many indices each part has.
fn by_part(mesh: &mut Mesh) -> [u32; city::PARTS] {
    let kind =
        |t: &[u32; 3]| (mesh.vertices[t[0] as usize].aux[0].round() as usize).min(city::PARTS - 1);
    let mut triangles: Vec<[u32; 3]> = mesh.indices.as_chunks::<3>().0.to_vec();
    triangles.sort_by_key(|t| kind(t));
    let mut counts = [0u32; city::PARTS];
    for t in &triangles {
        counts[kind(t)] += 3;
    }
    mesh.indices = triangles.into_iter().flatten().collect();
    counts
}

/// One level of a museum model, built while the museum comes near
/// (`stream`): the full scan at `step` 0, a quarter of its triangles each
/// step on. Measured by the simplifier's own error rather than by
/// [`Mesh::distance`], which on a scan of thousands of triangles would take
/// longer than the frame it is built in. Their colour is the scan's own and
/// changes as little as its shape, so the error is the one measure.
#[cfg(test)]
fn streamed(model: Model, step: u32) -> (Vec<Packed>, Vec<u32>, f32) {
    debug_assert!(model.is_streamed());
    COARSER.set(step);
    CAST_ERROR.set(0.0);
    let mut mesh = optimized(model.build());
    COARSER.set(0);
    // A vertex whose faces all collapsed (a rod's end ground to a point)
    // has no normal: outward from the model's middle.
    let n = mesh.vertices.len().max(1) as f32;
    let middle = mesh
        .vertices
        .iter()
        .fold(Vec3::ZERO, |a, v| a + Vec3::from_array(v.pos) / n);
    for v in &mut mesh.vertices {
        if Vec3::from_array(v.normal).length_squared() < 1e-6 {
            v.normal = (Vec3::from_array(v.pos) - middle)
                .try_normalize()
                .unwrap_or(Vec3::Y)
                .to_array();
        }
    }
    (
        mesh.vertices.iter().map(Packed::from).collect(),
        mesh.indices,
        CAST_ERROR.get(),
    )
}

/// The museum's models as they are drawn, every level of each, built once
/// and kept in `assets/museum/models.bin`, so the dive only copies them to
/// the GPU as the museum comes near (`stream`) and never builds them while
/// it runs. `museum_models_are_baked` builds them again and checks the file;
/// `DIVE3D_BAKE=1 cargo test --release museum_models_are_baked` writes it.
///
/// The file, little-endian: `MUSEUM1\0`, the size of a [`Packed`] vertex,
/// the number of models; then each model's name, its number of levels, and
/// each level's error, vertex and index counts followed by its vertices and
/// its indices.
pub mod baked {
    use super::{Model, Packed};

    pub const FILE: &str = "assets/museum/models.bin";
    const MAGIC: &[u8; 8] = b"MUSEUM1\0";
    static DATA: &[u8] = include_bytes!("../../assets/museum/models.bin");

    /// One level: its error against the full model, and its vertices and
    /// indices as the buffers take them.
    pub struct Level<'a> {
        pub error: f32,
        pub vertices: &'a [u8],
        pub indices: &'a [u8],
    }

    impl Level<'_> {
        pub fn vertex_count(&self) -> u32 {
            (self.vertices.len() / size_of::<Packed>()) as u32
        }

        pub fn index_count(&self) -> u32 {
            (self.indices.len() / 4) as u32
        }
    }

    /// Reads a baked file from its start.
    struct Reader<'a>(&'a [u8], usize);

    impl<'a> Reader<'a> {
        fn take(&mut self, n: usize) -> &'a [u8] {
            let bytes = &self.0[self.1..self.1 + n];
            self.1 += n;
            bytes
        }

        fn word(&mut self) -> u32 {
            u32::from_le_bytes(self.take(4).try_into().expect("four bytes"))
        }
    }

    /// Every baked model with its levels, read from the file in place.
    pub fn models() -> Vec<(Model, Vec<Level<'static>>)> {
        read(DATA)
    }

    /// Every model with its levels in baked `data`.
    pub fn read(data: &[u8]) -> Vec<(Model, Vec<Level<'_>>)> {
        let mut r = Reader(data, 0);
        assert_eq!(r.take(8), MAGIC, "{FILE} is not baked models");
        assert_eq!(
            r.word() as usize,
            size_of::<Packed>(),
            "{FILE}: bake it again"
        );
        (0..r.word())
            .map(|_| {
                let length = r.word() as usize;
                let name = std::str::from_utf8(r.take(length)).expect("a name");
                let model = *Model::ALL
                    .iter()
                    .find(|m| format!("{m:?}") == name)
                    .unwrap_or_else(|| panic!("{FILE}: no model {name}"));
                let levels = (0..r.word())
                    .map(|_| {
                        let error = f32::from_bits(r.word());
                        let (vertices, indices) = (r.word() as usize, r.word() as usize);
                        Level {
                            error,
                            vertices: r.take(vertices * size_of::<Packed>()),
                            indices: r.take(indices * 4),
                        }
                    })
                    .collect();
                (model, levels)
            })
            .collect()
    }

    /// The file's bytes, the models built afresh: a scan's full detail and
    /// its coarser levels, the others whole.
    #[cfg(test)]
    pub fn bake() -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        let word = |out: &mut Vec<u8>, n: usize| out.extend((n as u32).to_le_bytes());
        word(&mut out, size_of::<Packed>());
        word(&mut out, Model::streamed().count());
        for model in Model::streamed() {
            let name = format!("{model:?}");
            word(&mut out, name.len());
            out.extend(name.as_bytes());
            let levels = if model.is_scan() { super::LODS } else { 1 };
            word(&mut out, levels);
            let mut finer = 0.0f32;
            for step in 0..levels {
                let (vertices, indices, error) = super::streamed(model, step as u32);
                // A coarser level is never nearer the scan than the one
                // before, whatever the sloppy simplifier measures of a thin
                // shape: the renderer picks a level by its error.
                let error = if step > 0 {
                    error.max(finer.next_up())
                } else {
                    error
                };
                finer = error;
                out.extend(error.to_bits().to_le_bytes());
                word(&mut out, vertices.len());
                word(&mut out, indices.len());
                out.extend(bytemuck::cast_slice(&vertices));
                out.extend(bytemuck::cast_slice(&indices));
            }
        }
        out
    }
}

impl Library {
    /// The library, its models built on up to three threads (the UI keeps the
    /// fourth core). Building a model uses only its own thread's state, and
    /// the buffers are filled in model order, so the result is exactly the
    /// serial build's (`build_serial`, which a test compares it with).
    /// One library for every test of a test binary: building it takes the
    /// better part of a minute in a test build, and the tests that read it
    /// only read it.
    #[cfg(test)]
    pub fn shared() -> &'static Self {
        static SHARED: std::sync::OnceLock<Library> = std::sync::OnceLock::new();
        SHARED.get_or_init(Self::build)
    }

    pub fn build() -> Self {
        let _span = tracing::info_span!("dive3d model library").entered();
        let threads = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .saturating_sub(1)
            .clamp(1, 3);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let built: Vec<std::sync::Mutex<Option<Built>>> =
            Model::ALL.iter().map(|_| Default::default()).collect();
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    // Models are taken as threads come free, so the work is
                    // shared evenly whatever each costs.
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(&model) = Model::ALL.get(i) else {
                            break;
                        };
                        *built[i].lock().unwrap() = Some(Built::of(model));
                    }
                });
            }
        });
        Self::assemble(
            built
                .into_iter()
                .map(|b| b.into_inner().unwrap().expect("every model is built")),
        )
    }

    /// The same library, built on one thread: what [`Library::build`] must equal.
    #[cfg(test)]
    fn build_serial() -> Self {
        Self::assemble(Model::ALL.iter().map(|&m| Built::of(m)))
    }

    fn assemble(models: impl Iterator<Item = Built>) -> Self {
        let mut bounds = Vec::new();
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let mut lods = Vec::new();
        let mut sealed = Vec::new();
        let mut reach = Vec::new();
        for built in models {
            bounds.push(built.levels[0].bounds());
            sealed.push(built.sealed);
            reach.push(built.reach);
            let mut list = Vec::new();
            for ((mesh, m), &parts) in built.levels.iter().zip(&built.measures).zip(&built.parts) {
                list.push(Lod {
                    first: indices.len() as u32,
                    count: mesh.indices.len() as u32,
                    base: vertices.len() as i32,
                    vertices: mesh.vertices.len() as u32,
                    error: m.error,
                    stray: m.stray,
                    edge: m.edge,
                    reach: m.reach,
                    span: m.span,
                    parts,
                });
                vertices.extend(mesh.vertices.iter().map(Packed::from));
                indices.extend_from_slice(&mesh.indices);
            }
            lods.push(list);
        }
        // Every build of the library is the same: the first to finish sets
        // them.
        let _ = BOUNDS.set(bounds);
        Self {
            vertices,
            indices,
            lods,
            sealed,
            reach,
        }
    }
}

/// Each model's box in its own space, `[lowest, highest]` corner, from its
/// full mesh, as the library builds them ([`bounds`]).
/// The box a model is taken to fill before its mesh is built.
const UNIT_BOX: [[f32; 3]; 2] = [[-1.0; 3], [1.0; 3]];

static BOUNDS: std::sync::OnceLock<Vec<[[f32; 3]; 2]>> = std::sync::OnceLock::new();

/// Model `index`'s box in its own space (of [`Model::ALL`]). Until the
/// library is built, and for a model built later (the museum's), the box
/// most models are made in, -1 to 1.
pub fn bounds(index: usize) -> [[f32; 3]; 2] {
    BOUNDS
        .get()
        .and_then(|b| b.get(index).copied())
        .unwrap_or(UNIT_BOX)
}

/// A triangle measured from a vertex in [`Mesh::distance`]: how far, which,
/// the nearest point's weights on it, and the gap to it.
type Nearest = (f32, [u32; 3], [f32; 3], Vec3);

/// A mesh's triangles bucketed in a grid over its bounds, for
/// [`Mesh::distance`]: a triangle in every cell its bounds overlap.
struct TriangleGrid {
    min: Vec3,
    size: Vec3,
    cells: [usize; 3],
    buckets: Vec<Vec<usize>>,
}

impl TriangleGrid {
    /// For tests: search the whole grid, as the exhaustive measure did.
    #[cfg(test)]
    const EVERYTHING: std::thread::LocalKey<std::cell::Cell<bool>> = {
        thread_local!(static E: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
        E
    };

    fn new(triangles: &[[u32; 3]], corners: impl Fn(&[u32; 3]) -> [[f32; 3]; 3]) -> Self {
        let bounds: Vec<(Vec3, Vec3)> = triangles
            .iter()
            .map(|t| {
                let c = corners(t).map(Vec3::from_array);
                (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]))
            })
            .collect();
        let (lo, hi) = bounds.iter().fold(
            (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
            |(lo, hi), b| (lo.min(b.0), hi.max(b.1)),
        );
        let (lo, hi) = if bounds.is_empty() {
            (Vec3::ZERO, Vec3::ONE)
        } else {
            (lo, hi)
        };
        // About two triangles a cell, cells as near cubes as the bounds let.
        let extent = (hi - lo).max(Vec3::splat(1e-4));
        let side = (extent.x * extent.y * extent.z / (triangles.len().max(1) as f32 / 2.0)).cbrt();
        let cells = [0, 1, 2].map(|k| ((extent[k] / side).ceil() as usize).clamp(1, 96));
        let size = Vec3::new(
            extent.x / cells[0] as f32,
            extent.y / cells[1] as f32,
            extent.z / cells[2] as f32,
        );
        let mut grid = Self {
            min: lo,
            size,
            cells,
            buckets: vec![Vec::new(); cells[0] * cells[1] * cells[2]],
        };
        for (i, (a, b)) in bounds.iter().enumerate() {
            let (a, b) = (grid.cell(*a), grid.cell(*b));
            for x in a[0]..=b[0] {
                for y in a[1]..=b[1] {
                    for z in a[2]..=b[2] {
                        let at = grid.index([x, y, z]);
                        grid.buckets[at].push(i);
                    }
                }
            }
        }
        grid
    }

    fn cell(&self, p: Vec3) -> [usize; 3] {
        [0, 1, 2].map(|k| {
            let c = ((p[k] - self.min[k]) / self.size[k]).floor();
            (c.max(0.0) as usize).min(self.cells[k] - 1)
        })
    }

    fn index(&self, c: [usize; 3]) -> usize {
        (c[0] * self.cells[1] + c[1]) * self.cells[2] + c[2]
    }

    /// Hand `visit` the triangles of the cells round `p`, shell by shell
    /// outward, with the nearest distance it has found so far to keep up;
    /// done once every cell not yet searched lies farther than that (and a
    /// margin past what [`Mesh::distance`] takes as equally near).
    fn search(&self, p: Vec3, mut visit: impl FnMut(&[usize], &mut f32)) {
        let c = self.cell(p);
        let mut closest = f32::MAX;
        #[cfg(test)]
        let everything = Self::EVERYTHING.with(std::cell::Cell::get);
        #[cfg(not(test))]
        let everything = false;
        for r in 0usize.. {
            let lo = c.map(|k| k.saturating_sub(r));
            let hi = [0, 1, 2].map(|k| (c[k] + r).min(self.cells[k] - 1));
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    for z in lo[2]..=hi[2] {
                        // Only the shell: the inside was searched before.
                        let shell = [x, y, z].iter().zip(c).any(|(&v, k)| v.abs_diff(k) == r);
                        if shell {
                            visit(&self.buckets[self.index([x, y, z])], &mut closest);
                        }
                    }
                }
            }
            // How near anything outside the searched block can be: its nearest
            // face that is not the grid's own edge.
            let mut bound = f32::MAX;
            for k in 0..3 {
                if lo[k] > 0 {
                    bound = bound.min(p[k] - (self.min[k] + lo[k] as f32 * self.size[k]));
                }
                if hi[k] + 1 < self.cells[k] {
                    bound = bound.min(self.min[k] + (hi[k] + 1) as f32 * self.size[k] - p[k]);
                }
            }
            if bound == f32::MAX {
                return;
            }
            if !everything && bound > closest + 2e-3 {
                return;
            }
        }
    }
}

impl Mesh {
    /// How far any of this mesh's vertices lies from `other`'s surface; and
    /// how far `other`'s colour and normal there stray from the vertex's own,
    /// the larger of the two, the normal's by the sine of the angle between.
    ///
    /// Each vertex is held against the triangles near it only, found in a
    /// grid of `other`'s triangles searched outward until nothing farther
    /// can be nearer; the triangles it does measure, in their order in
    /// `other`, are every one the exhaustive search would have picked from,
    /// so the answer is the same to the bit (`the_grid_finds_what_the_brute_force_does`).
    fn distance(&self, other: &Mesh) -> (f32, f32, [f32; 3]) {
        let triangles: Vec<[u32; 3]> = other.indices.as_chunks::<3>().0.to_vec();
        let corner = |t: &[u32; 3]| t.map(|i| other.vertices[i as usize].pos);
        let grid = TriangleGrid::new(&triangles, |t| corner(t));
        let (mut far, mut stray, mut reach) = (0.0f32, 0.0f32, [0.0f32; 3]);
        let mut seen = vec![u32::MAX; triangles.len()];
        for (stamp, v) in self.vertices.iter().enumerate() {
            let measure = |t: &[u32; 3]| {
                let c = corner(t);
                let w = closest_on_triangle(v.pos, c);
                let q = Vec3::from_array(c[0]) * w[0]
                    + Vec3::from_array(c[1]) * w[1]
                    + Vec3::from_array(c[2]) * w[2];
                let gap = Vec3::from_array(v.pos) - q;
                (gap.length(), *t, w, gap)
            };
            let mut nearest: Vec<(usize, Nearest)> = Vec::new();
            grid.search(Vec3::from_array(v.pos), |found, closest| {
                for &i in found {
                    if seen[i] != stamp as u32 {
                        seen[i] = stamp as u32;
                        let m = measure(&triangles[i]);
                        *closest = closest.min(m.0);
                        nearest.push((i, m));
                    }
                }
            });
            // In `other`'s order, as the exhaustive search met them: the
            // first of equal ones, and `max_by`'s last, are the same.
            nearest.sort_unstable_by_key(|n| n.0);
            let nearest: Vec<Nearest> = nearest.into_iter().map(|n| n.1).collect();
            let best = nearest.iter().map(|n| n.0).fold(f32::MAX, f32::min);
            far = far.max(best);
            if let Some(n) = nearest.iter().find(|n| n.0 == best) {
                reach = [0, 1, 2].map(|k| reach[k].max(n.3[k].abs()));
            }
            let blend = |t: [u32; 3], w: [f32; 3], f: fn(&Vertex) -> [f32; 3]| {
                let [a, b, c] = t.map(|i| f(&other.vertices[i as usize]));
                [0, 1, 2].map(|k| a[k] * w[0] + b[k] * w[1] + c[k] * w[2])
            };
            // Where creases meet at the nearest point, the side facing the
            // way this vertex does.
            let (t, w) = nearest
                .iter()
                .filter(|n| n.0 <= best + 1e-4)
                .map(|n| (n.1, n.2))
                .max_by(|a, b| {
                    let facing = |(t, w): &([u32; 3], [f32; 3])| {
                        Vec3::from_array(blend(*t, *w, |v| v.normal))
                            .normalize_or_zero()
                            .dot(Vec3::from_array(v.normal))
                    };
                    facing(a).total_cmp(&facing(b))
                })
                .expect("a triangle");
            let colour = blend(t, w, |v| v.colour);
            let normal = Vec3::from_array(blend(t, w, |v| v.normal)).normalize_or_zero();
            // Colours relative to their brightness: countershading runs past 1.
            let tint = (0..3)
                .map(|k| (colour[k] - v.colour[k]).abs() / colour[k].max(v.colour[k]).max(0.1))
                .fold(0.0, f32::max);
            let n = normal.cross(Vec3::from_array(v.normal));
            stray = stray.max(tint).max(n.length());
        }
        (far, stray, reach)
    }

    /// [`Mesh::distance`] by measuring every triangle: what the grid must
    /// agree with.
    #[cfg(test)]
    fn distance_exhaustively(&self, other: &Mesh) -> (f32, f32, [f32; 3]) {
        let everything = TriangleGrid::EVERYTHING.with(|e| e.replace(true));
        let answer = self.distance(other);
        TriangleGrid::EVERYTHING.with(|e| e.set(everything));
        answer
    }

    /// The longest edge of the triangles this mesh has and `full` has not:
    /// how coarse the parts it changed are.
    fn longest_new_edge(&self, full: &Mesh) -> (f32, [f32; 3]) {
        let key = |m: &Mesh, t: &[u32; 3]| {
            let mut k = t.map(|i| m.vertices[i as usize].pos.map(|c| (c * 1e4).round() as i64));
            k.sort();
            k
        };
        let old: std::collections::HashSet<_> = full
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| key(full, t))
            .collect();
        let (mut longest, mut span) = (0.0f32, [0.0f32; 3]);
        for t in self.indices.as_chunks::<3>().0 {
            if old.contains(&key(self, t)) {
                continue;
            }
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let d = Vec3::from_array(self.vertices[a as usize].pos)
                    - Vec3::from_array(self.vertices[b as usize].pos);
                longest = longest.max(d.length());
                span = [0, 1, 2].map(|k| span[k].max(d[k].abs()));
            }
        }
        (longest, span)
    }

    /// Whether the mesh is closed, every edge shared by exactly two triangles
    /// running it opposite ways, so that from outside its back faces are
    /// always hidden behind its front ones; and if so, whether it is wound
    /// counter-clockwise seen from outside. Fins, sails and fronds are open.
    pub fn closed(&self) -> Option<bool> {
        use std::collections::HashMap;
        // Vertices at the same place are one, whatever their normals.
        let mut welded = HashMap::new();
        let ids: Vec<usize> = self
            .vertices
            .iter()
            .map(|v| {
                let key = v.pos.map(|c| (c * 1e4).round() as i64);
                let next = welded.len();
                *welded.entry(key).or_insert(next)
            })
            .collect();
        let mut edges: HashMap<(usize, usize), u32> = HashMap::new();
        let mut volume = 0.0f64;
        for t in self.indices.as_chunks::<3>().0 {
            let [a, b, c] = [0, 1, 2].map(|k| ids[t[k] as usize]);
            // Slivers where two corners meet, as at a sphere's poles, cover
            // nothing.
            if a == b || b == c || c == a {
                continue;
            }
            for edge in [(a, b), (b, c), (c, a)] {
                *edges.entry(edge).or_default() += 1;
            }
            let [p, q, r] = [0, 1, 2].map(|k| self.vertices[t[k] as usize].pos.map(f64::from));
            volume += p[0] * (q[1] * r[2] - q[2] * r[1])
                + p[1] * (q[2] * r[0] - q[0] * r[2])
                + p[2] * (q[0] * r[1] - q[1] * r[0]);
        }
        let closed = !edges.is_empty()
            && edges
                .iter()
                .all(|(&(a, b), &n)| n == 1 && edges.get(&(b, a)) == Some(&1));
        closed.then_some(volume > 0.0)
    }
}

/// The two ledges in the blue hole's wall, as shares of its depth from the
/// floor: each an overhang with a recess under it, where the stalactites
/// hang (`world::blue_hole`).
pub const HOLE_LEDGES: [f32; 2] = [0.40, 0.66];

/// How many nooks the blue hole's wall is eaten into.
pub const HOLE_NOOKS: usize = 30;

/// The blue hole's nook `k`, in its frame: its angle round the wall, its
/// height up it, its half-width (radians) and half-height, and how deep it
/// goes into the rock. Scattered down the whole shaft, more of them below
/// the halocline, where the sulphide has eaten at the limestone.
pub fn hole_nook(k: usize) -> (f32, f32, f32, f32, f32) {
    let k = k as u32;
    let a = (k as f32 + 0.6 * jitter(k, 9600)) / HOLE_NOOKS as f32 * TAU;
    let y = 0.30 + 0.58 * jitter(k, 9601).powf(1.3);
    let wide = 0.10 + 0.12 * jitter(k, 9602);
    let high = 0.025 + 0.035 * jitter(k, 9603);
    let deep = 0.09 + 0.09 * jitter(k, 9604);
    (a, y, wide, high, deep)
}

/// The blue hole's wall's radius at angle `a` round it and height `y` up it,
/// in its own frame: lumpy rock, the two ledges' overhangs with their
/// recesses under them, nooks eaten into it and crannies along its beds,
/// the talus at its foot.
pub fn hole_wall_radius(a: f32, y: f32) -> f32 {
    let lumps = 0.030 * (a * 7.0 + y * 9.0).sin()
        + 0.018 * (a * 13.0 - y * 17.0 + 1.3).sin()
        + 0.010 * (a * 29.0 + y * 31.0).sin();
    let mut r = 1.0 + lumps;
    for k in 0..HOLE_NOOKS {
        let (na, ny, wide, high, deep) = hole_nook(k);
        let mut da = (a - na).rem_euclid(TAU);
        if da > PI {
            da -= TAU;
        }
        // Flat-floored, round-roofed: a pocket, not a dimple.
        let dy = (y - ny) / high;
        let dy = if dy < 0.0 { dy * 1.6 } else { dy };
        let q = (da / wide).powi(2) + dy * dy;
        r += deep * (-q * q).exp();
    }
    // Crannies: the softer beds weathered back into dark slots, broken
    // along their length.
    for (bed, k) in [(0.18f32, 1.0f32), (0.53, 2.0), (0.79, 3.0)] {
        let wander = 0.012 * (a * 4.0 + k).sin();
        let slot = (-((y - bed - wander) / 0.012).powi(2)).exp();
        let broken = smooth01(0.1, 0.5, (a * (3.0 + k) + k * 1.7).sin());
        r += 0.05 * slot * broken;
    }
    for &ledge in &HOLE_LEDGES {
        let wander = 0.015 * (a * 3.0 + ledge * 20.0).sin();
        // Each ledge is broken: stout in places, gone in others.
        let stout = smooth01(
            -0.3,
            0.6,
            (a * 2.0 + ledge * 9.0).sin() + 0.4 * (a * 5.0).sin(),
        );
        let lip = (-((y - ledge - wander) / 0.025).powi(2)).exp();
        let recess = (-((y - ledge - wander + 0.06) / 0.045).powi(2)).exp();
        r += (0.08 * recess - 0.06 * lip) * stout;
    }
    r - 0.16 * smooth01(0.10, 0.0, y)
}

/// A patch of seagrass (`Model::Seagrass`).
fn seagrass() -> Mesh {
    // Turtle grass after photographs of real beds: narrow ribbons of every
    // length, arching over as they rise and turning on themselves, most of
    // them green, some yellowed, the odd one dead and brown; their tips
    // paler and browner where the epiphytes crust them.
    let mut m = Mesh::default();
    let blades = fewer(44, 10);
    let rows = fewer(4, 2);
    for b in 0..blades {
        let h = |k: u32| jitter(b as u32, 900 + k);
        // Scattered over the disc, denser to the middle.
        let a = h(0) * TAU;
        let r = h(1).sqrt() * 0.95;
        let foot = Vec3::new(a.cos() * r, 0.0, a.sin() * r);
        let tall = 0.5 + 0.55 * h(2) * h(2).sqrt();
        let heading = h(3) * TAU;
        let lean = Vec3::new(heading.cos(), 0.0, heading.sin()) * (0.12 + 0.5 * h(4)) * tall;
        let width = 0.024 + 0.014 * h(5);
        let turn = (h(7) - 0.5) * 1.6;
        let (green, tip) = match h(6) {
            v if v < 0.08 => ([0.36, 0.28, 0.16], [0.42, 0.34, 0.22]),
            v if v < 0.30 => ([0.40, 0.50, 0.18], [0.62, 0.58, 0.32]),
            v => {
                let shade = 0.8 + 0.35 * v;
                (
                    [0.24 * shade, 0.50 * shade, 0.18 * shade],
                    [0.58, 0.56, 0.34],
                )
            }
        };
        let mut previous: Option<(u32, u32)> = None;
        for i in 0..=rows {
            let t = i as f32 / rows as f32;
            let at = foot + Vec3::Y * (tall * t * (1.0 - 0.25 * t * h(4))) + lean * (t * t);
            // The strap faces across its lean, turning a little as it rises.
            let spin = heading + PI * 0.5 + turn * t;
            let face = Vec3::new(spin.cos(), 0.0, spin.sin());
            let k = smooth01(0.55, 1.0, t);
            let colour = [0, 1, 2].map(|j| green[j] + (tip[j] - green[j]) * k);
            let w = width * (1.0 - 0.6 * t * t);
            let left = m.vertex((at - face * w).to_array(), colour, [0.0, t * tall]);
            let right = m.vertex((at + face * w).to_array(), colour, [0.0, t * tall]);
            if let Some((pl, pr)) = previous {
                m.quad(pl, pr, right, left);
            }
            previous = Some((left, right));
        }
    }
    m.smooth()
}

/// `smoothstep`.
fn smooth01(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A red mangrove's prop roots (`Model::Mangrove`).
fn mangrove(stand: u32) -> Mesh {
    let bark = [0.34, 0.28, 0.22];
    let crust = [0.62, 0.55, 0.42];
    let sponge = [0.78, 0.42, 0.18];
    let algae = [0.30, 0.38, 0.22];
    let mut m = Mesh::default();
    // The trunk, out through the surface.
    m.append(rod([0.0, 0.62, 0.0], [0.02, 1.15, -0.01], 0.07, 0.06, bark));
    // Each stand its own: more or fewer roots, leaving the trunk higher or
    // lower, reaching further to one side than the other.
    let stand_h = |n: u32| jitter(stand + 7, 990 + n);
    let roots = fewer(9 + 2 * stand as usize, 5);
    let (lop, lop_at) = (0.45 * stand_h(0), stand_h(1) * TAU);
    let high = 0.2 + 0.25 * stand_h(2);
    let spans = fewer(7, 4);
    for k in 0..roots {
        let h = |n: u32| jitter(k as u32 + 16 * stand, 950 + n);
        let a = (k as f32 + 0.4 * h(0)) / roots as f32 * TAU;
        let out = Vec3::new(a.cos(), 0.0, a.sin());
        let from = Vec3::new(0.0, 0.5 + high + 0.32 * h(1), 0.0) + out * 0.04;
        let reach = (0.45 + 0.5 * h(2)) * (1.0 + lop * (a - lop_at).cos());
        let to = out * reach + Vec3::new(0.0, -0.03, 0.0);
        // A high arch, out first and then down: a quadratic through a
        // point well out and a little above where it leaves the trunk.
        let bend = out * (reach * 0.55) + Vec3::Y * (from.y + 0.08);
        let blotch = h(3) < 0.4;
        let knots: Vec<Knot> = (0..=spans)
            .map(|i| {
                let t = i as f32 / spans as f32;
                let at = from * (1.0 - t) * (1.0 - t) + bend * 2.0 * t * (1.0 - t) + to * t * t;
                // Crusted where the root stands in the water low down,
                // green with algae higher, bare bark near the trunk.
                let low = smooth01(0.35, 0.0, at.y);
                let mid = smooth01(0.7, 0.4, at.y) * (1.0 - low);
                let mut c = [0, 1, 2].map(|j| bark[j] + (algae[j] - bark[j]) * mid);
                c = [0, 1, 2].map(|j| c[j] + (crust[j] - c[j]) * low);
                if blotch && (0.1..0.25).contains(&at.y) {
                    c = sponge;
                }
                Knot {
                    at,
                    radius: 0.026 - 0.010 * t,
                    colour: c,
                    aux: [0.0; 2],
                }
            })
            .collect();
        m.append(tube(&knots, 6, 4));
    }
    // What hangs free and moves in the current: aerial roots dropping
    // straight from the trunk, not yet in the floor, and streamers of algae
    // trailing from the arches. Each carries in `aux.y` how far it is from
    // where it hangs to its free tip, so the shader's sway (`anim::SWAY`)
    // stirs the tips while the arches, rooted at both ends, stay put.
    if COARSER.get() == 0 {
        let hanging = |top: f32, tip: f32| {
            move |p: [f32; 3]| [0.0, ((top - p[1]) / (top - tip).max(1e-3)).clamp(0.0, 1.0)]
        };
        for k in 0..4 {
            let a = k as f32 * 1.7 + 0.3;
            let at = Vec3::new(a.cos() * 0.08, 0.0, a.sin() * 0.08);
            let (top, tip) = (0.95, 0.30 + 0.12 * k as f32);
            m.append(
                rod(
                    (at + Vec3::Y * top).to_array(),
                    (at + Vec3::Y * tip).to_array(),
                    0.010,
                    0.006,
                    bark,
                )
                .with_aux(hanging(top, tip)),
            );
        }
        for k in 0..roots {
            if jitter(k as u32 + 16 * stand, 960) < 0.45 {
                continue;
            }
            let h = |n: u32| jitter(k as u32 + 16 * stand, 950 + n);
            // Where this root's arch is highest, a third of the way out.
            let a = (k as f32 + 0.4 * h(0)) / roots as f32 * TAU;
            let out = Vec3::new(a.cos(), 0.0, a.sin());
            let reach = (0.45 + 0.5 * h(2)) * (1.0 + lop * (a - lop_at).cos());
            let from = Vec3::new(0.0, 0.5 + high + 0.32 * h(1), 0.0) + out * 0.04;
            let bend = out * (reach * 0.55) + Vec3::Y * (from.y + 0.08);
            let t = 0.35;
            let at =
                from * (1.0 - t) * (1.0 - t) + bend * 2.0 * t * (1.0 - t) + out * reach * t * t;
            for j in 0..3 {
                let side = Vec3::new(-out.z, 0.0, out.x) * (0.012 * (j as f32 - 1.0));
                let top = at.y - 0.01;
                let tip = top - (0.10 + 0.14 * jitter(k as u32 * 3 + j, 970 + stand));
                m.append(
                    rod(
                        (at + side).with_y(top).to_array(),
                        (at + side * 1.6).with_y(tip).to_array(),
                        0.006,
                        0.002,
                        algae,
                    )
                    .with_aux(hanging(top, tip)),
                );
            }
        }
    }
    m
}

/// A glass sponge (`Model::GlassSponge`): a slender tube flaring at its
/// rim, its wall a lattice of ribs spiralling both ways round it and hoops
/// across them, flat strips facing out, so the silica lattice is open.
fn glass_sponge() -> Mesh {
    // A hexactinellid's vase, after the glass-sponge reefs of the Pacific
    // shelf: a thin-walled tube that swells, narrows and flares into a
    // ruffled rim, lobed rather than round, with two smaller tubes budded
    // from its flank, each open at the top. The silica lattice is too fine to
    // model: it shows as a faint diagonal mesh in the colour, cream where the
    // spicules cross.
    let vase = |salt: u32, tall: f32| {
        let outside = [
            (0.0, 0.0),
            (0.17, 0.0),
            (0.20, 0.12 * tall),
            (0.24, 0.40 * tall),
            (0.21, 0.66 * tall),
            (0.27, 0.88 * tall),
            (0.34, 1.0 * tall),
        ];
        let inside = [
            (0.34, 1.0 * tall),
            (0.30, 1.0 * tall),
            (0.22, 0.86 * tall),
            (0.17, 0.62 * tall),
            (0.15, 0.30 * tall),
            (0.0, 0.25 * tall),
        ];
        let phase = jitter(1, salt) * TAU;
        let shape = move |y: f32, a: f32| {
            // Lobes round the tube, and the rim ruffled finer still.
            let lobes = 0.10 * (a * 3.0 + phase).sin() + 0.06 * (a * 5.0 + phase * 2.0).sin();
            let ruffle = 0.08 * smooth01(0.75 * tall, tall, y) * (a * 9.0 + phase).sin();
            1.0 + lobes + ruffle
        };
        let aux = move |y: f32| [0.0, (y / tall).min(1.0)];
        let mut m = lathe_down_to(
            &outside,
            18,
            8,
            shape,
            move |y, a| {
                let t = y / tall;
                // The lattice's diamonds: pale where the spicule bundles
                // cross, the thin wall between them darker, so the tube reads
                // as a sieve rather than a pipe.
                let cross = ((a * 4.0 + t * 7.0).sin() * (a * 4.0 - t * 7.0).sin()).abs();
                let mesh = 0.62 + 0.38 * (1.0 - cross).powi(3);
                // Grey-brown silt round the foot, clean above.
                let clean = smooth01(0.0, 0.35, t);
                let k = mesh * (0.55 + 0.45 * clean) * 0.78;
                [0.92 * k, 0.88 * k, 0.78 * k]
            },
            aux,
        );
        // The inner wall, in its own shadow: the opening reads as a hole.
        m.append(lathe_down_to(
            &inside,
            18,
            8,
            shape,
            move |y, _| {
                let k = 0.22 + 0.18 * (y / tall);
                [0.80 * k, 0.78 * k, 0.72 * k]
            },
            aux,
        ));
        m
    };
    let mut m = vase(5, 1.0);
    // The buds: smaller tubes leaning out from low on the flank.
    for (k, (angle, size, lean, at)) in
        [(0.6f32, 0.55f32, 0.55f32, 0.18f32), (3.4, 0.42, 0.75, 0.30)]
            .into_iter()
            .enumerate()
    {
        let bud = vase(11 + k as u32, 1.0).scaled([size, size, size]);
        let (s, c) = lean.sin_cos();
        let (sa, ca) = angle.sin_cos();
        let tilt = move |p: [f32; 3]| {
            // Lean over toward +x, then turn to `angle` and set on the flank.
            let x = p[0] * c + p[1] * s;
            let y = -p[0] * s + p[1] * c;
            [x * ca - p[2] * sa, y, x * sa + p[2] * ca]
        };
        let base = [0.12 * ca, at, 0.12 * sa];
        m.append(bud.map(
            move |p| {
                let q = tilt(p);
                [q[0] + base[0], q[1] + base[1], q[2] + base[2]]
            },
            tilt,
        ));
    }
    m
}

/// The blue hole's wall (`Model::HoleWall`).
fn hole_wall() -> Mesh {
    let mut m = Mesh::default();
    // Fine enough to carve the nooks and the crannies' slots.
    let around = fewer(144, 40);
    let up = fewer(72, 18);
    let radius = hole_wall_radius;
    let colour = |a: f32, y: f32| {
        // Strata: pale and grey beds, a few of them ochre, wavering round
        // the shaft, each mottled in patches.
        let bed = (y * 13.0 + 0.5 * (a * 3.0).sin()).sin();
        let fine = (y * 47.0 + 0.6 * (a * 5.0).cos()).sin();
        let pale = [0.70, 0.69, 0.64];
        let grey = [0.44, 0.45, 0.46];
        let ochre = [0.56, 0.47, 0.36];
        let c = if bed > 0.25 {
            pale
        } else if bed > -0.65 {
            grey
        } else {
            ochre
        };
        let patch = jitter(((a * 9.0) as i32 * 97 + (y * 25.0) as i32) as u32, 960);
        let streak = 0.92 + 0.08 * (a * 41.0).sin() * (a * 17.0 + y * 3.0).cos();
        // Darker down the shaft, where the light from the mouth has gone.
        let k = (0.90 + 0.08 * fine) * streak * (0.80 + 0.35 * patch) * (0.55 + 0.45 * y.min(1.0));
        // The sulphide's faint stain under the halocline, and green growth
        // over the top, where the light falls.
        let stain = 0.35 * (-((y - 0.30) / 0.05).powi(2)).exp();
        let growth = smooth01(0.82, 0.98, y);
        let c = [0, 1, 2].map(|j| c[j] * k);
        let c = [0, 1, 2].map(|j| c[j] + ([0.22, 0.19, 0.16][j] - c[j]) * stain);
        [0, 1, 2].map(|j| c[j] + ([0.38, 0.44, 0.30][j] - c[j]) * growth * 0.6)
    };
    // The rows from just under the floor to the rim, then the lip turned
    // out over the bank: sharply, so the rock's projection turns from the
    // wall's across-and-up to the floor's on a sliver, not across a broad
    // sloping band it would smear.
    let mut rows: Vec<(f32, f32)> = (0..=up)
        .map(|i| (-0.04 + 1.04 * i as f32 / up as f32, 0.0))
        .collect();
    rows.push((1.03, 0.0));
    rows.push((1.036, 0.03));
    rows.push((1.045, 0.15));
    rows.push((1.06, 0.32));
    let mut grid = Vec::with_capacity(rows.len());
    for &(y, flare) in &rows {
        let ring: Vec<u32> = (0..around)
            .map(|k| {
                let a = k as f32 / around as f32 * TAU;
                let r = radius(a, y.min(1.0)) + flare;
                // The deeper into a nook or a cranny, the darker: the light
                // down the shaft does not reach in.
                let shade = 1.0 - ((r - flare - 1.04) * 5.0).clamp(0.0, 0.65);
                m.vertex(
                    [a.cos() * r, y, a.sin() * r],
                    colour(a, y.min(1.0)).map(|c| c * shade),
                    [0.0; 2],
                )
            })
            .collect();
        grid.push(ring);
    }
    for j in 0..grid.len() - 1 {
        for k in 0..around {
            let n = (k + 1) % around;
            // Wound to face in, toward the shaft's axis.
            m.quad(grid[j][k], grid[j][n], grid[j + 1][n], grid[j + 1][k]);
        }
    }
    m.smooth()
}

#[cfg(test)]
mod tests {

    /// A model's colour comes back from its packed vertex as it was, to
    /// within a step of its eight bits: a colour of 1 or less exactly as
    /// before the gain, a marking brighter than its instance with its
    /// brightness kept rather than cut to 1.
    #[test]
    fn colours_brighter_than_one_survive_packing() {
        let unpack = |p: Packed| {
            let gain = 1.0 + f32::from(255 - p.colour[3]) / 255.0 * (GAIN - 1.0);
            p.colour.map(|c| f32::from(c) / 255.0 * gain)
        };
        for colour in [
            [0.0, 0.0, 0.0],
            [0.3, 0.5, 1.0],
            [1.45, 1.45, 1.45],
            [6.0, 3.2, 1.0],
            [5.5, 5.4, 4.8],
            [8.0, 8.0, 8.0],
        ] {
            let packed = Packed::from(&Vertex {
                colour,
                ..Vertex::default()
            });
            if colour.iter().all(|&c| c <= 1.0) {
                assert_eq!(packed.colour[3], 255, "{colour:?} took a gain");
            }
            let back = unpack(packed);
            let most = colour.iter().fold(1.0f32, |m, &c| m.max(c));
            for k in 0..3 {
                assert!(
                    (back[k] - colour[k]).abs() <= most / 255.0 + 1e-4,
                    "{colour:?} came back as {back:?}"
                );
            }
        }
    }
    use super::*;

    /// The lofted bodies' normals face out of them: the vertex shader lights
    /// a model by its normals as they are, so a body wound inside out is lit
    /// from below, and a fish's back goes black under the sun.
    #[test]
    fn lofted_bodies_face_out() {
        let bodies = [
            ("fish", fish()),
            ("shark", shark()),
            ("whale", whale()),
            ("dolphin", dolphin(false)),
            ("turtle", turtle()),
            ("manta", manta()),
            ("penguin", penguin()),
            ("eel", eel(false)),
            ("ray", ray()),
            ("seal", seal(false)),
            ("sea lion", seal(true)),
        ];
        for (name, m) in bodies {
            // How far each normal points away from the body's long axis
            // (x): about 1 for a body facing out, about -1 inside out, and
            // about 0 for the sheet fins, which point across it either way.
            let out: Vec<f32> = m
                .vertices
                .iter()
                .map(|v| {
                    let r = (v.pos[1] * v.pos[1] + v.pos[2] * v.pos[2]).sqrt().max(1e-6);
                    (v.normal[1] * v.pos[1] + v.normal[2] * v.pos[2]) / r
                })
                .collect();
            let mean = out.iter().sum::<f32>() / out.len().max(1) as f32;
            assert!(mean > 0.1, "{name} faces {mean} out");
        }
    }

    #[test]
    fn closed_shapes_are_sealed_and_sheets_are_not() {
        let library = Library::shared();
        let sealed = |m: Model| library.sealed[Model::ALL.iter().position(|&n| n == m).unwrap()];
        let names: Vec<String> = Model::ALL
            .iter()
            .filter(|&&m| sealed(m))
            .map(|m| format!("{m:?}"))
            .collect();
        println!("sealed: {}", names.join(" "));
        assert!(sealed(Model::Box), "a box is closed");
        assert!(!sealed(Model::Plane), "a plane has two sides");
    }

    /// The grid's distances are the exhaustive search's, to the bit, for
    /// every level of a few models of different shapes (the whole library
    /// was checked once by hand, 2026-12-27: identical).
    #[test]
    fn the_grid_finds_what_the_brute_force_does() {
        for model in [Model::Box, Model::Tree, Model::Mussels] {
            let built = Built::of(model);
            let full = &built.levels[0];
            for level in &built.levels {
                assert_eq!(
                    format!("{:?}", full.distance(level)),
                    format!("{:?}", full.distance_exhaustively(level)),
                    "{model:?}"
                );
                assert_eq!(
                    format!("{:?}", level.distance(full)),
                    format!("{:?}", level.distance_exhaustively(full)),
                    "{model:?}"
                );
            }
        }
    }

    /// The threaded build is the serial one, byte for byte.
    #[test]
    fn the_parallel_library_is_the_serial_one() {
        let (a, b) = (Library::shared(), &Library::build_serial());
        assert_eq!(a.indices, b.indices);
        assert_eq!(a.sealed, b.sealed);
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&a.vertices),
            bytemuck::cast_slice::<_, u8>(&b.vertices)
        );
        let lods =
            |l: &Library| -> Vec<String> { l.lods.iter().map(|m| format!("{m:?}")).collect() };
        assert_eq!(lods(a), lods(b));
    }

    #[test]
    fn baked_models_have_sane_normals() {
        for (model, levels) in baked::models() {
            assert!(!levels.is_empty(), "{model:?} has no levels");
            assert_eq!(levels[0].error, 0.0, "{model:?}'s full detail is itself");
            for level in levels {
                let vertices: Vec<Packed> = bytemuck::pod_collect_to_vec(level.vertices);
                let indices: Vec<u32> = bytemuck::pod_collect_to_vec(level.indices);
                assert!(
                    !indices.is_empty() && indices.len().is_multiple_of(3),
                    "{model:?}"
                );
                for &i in &indices {
                    let n = vertices[i as usize].normal;
                    let (x, y, z) = (n[0] as f32, n[1] as f32, n[2] as f32);
                    assert!(x * x + y * y + z * z > 0.0, "{model:?} has a broken normal");
                }
            }
        }
    }

    #[test]
    fn every_model_builds_with_sane_normals() {
        let library = Library::shared();
        assert_eq!(library.lods.len(), Model::ALL.len());
        for (model, lods) in Model::ALL.iter().zip(&library.lods) {
            // The museum's are left empty, and come in baked (checked by
            // `baked_models_have_sane_normals`).
            if model.is_streamed() {
                continue;
            }
            println!(
                "{model:?}: {}",
                lods.iter()
                    .map(|l| format!(
                        "{} tris, error {:.3}, stray {:.3}, edge {:.3}",
                        l.count / 3,
                        l.error,
                        l.stray,
                        l.edge
                    ))
                    .collect::<Vec<_>>()
                    .join(" | ")
            );
            assert!(lods[0].error == 0.0, "{model:?}'s full detail is itself");
            for lod in lods {
                let (first, count, base) = (lod.first, lod.count, lod.base);
                assert!(count > 0 && count % 3 == 0, "{model:?} has no triangles");
                for &i in &library.indices[first as usize..(first + count) as usize] {
                    let v = library.vertices[(base as u32 + i) as usize];
                    let n = v.normal;
                    let (x, y, z) = (n[0] as f32, n[1] as f32, n[2] as f32);
                    assert!(x * x + y * y + z * z > 0.0, "{model:?} has a broken normal");
                }
            }
        }
    }
}
