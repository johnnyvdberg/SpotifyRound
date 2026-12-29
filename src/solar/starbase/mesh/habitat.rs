//! The habitat: a cylinder with a city on its inner wall, real buildings on
//! the curved ground with streets between, in three bands with a trough of
//! light between each; and its two end walls, terraces of windows with
//! buildings standing out of them.

use glam::Vec3;
use std::f32::consts::{PI, TAU};

use super::super::super::layout;
use super::super::super::models::part;
use super::super::super::tour::starbase::{
    BAY_RADIUS, HAB_LENGTH, HAB_RADIUS, HAB_START, THROAT, hab_end,
};
use super::{Builder, band, octagon, parts, round};

/// Bands of city a variant, and how long each piece is.
pub const CITY_VARIANTS: u32 = 4;
pub const CITY_LENGTH: f32 = 750.0;
/// Pieces along the habitat.
pub const CITY_RINGS: u32 = (HAB_LENGTH as f32 / CITY_LENGTH) as u32;
/// The light troughs: half their width (metres round the wall), and how
/// deep they are sunk.
const TROUGH: f32 = layout::BASE_TROUGH as f32;
const TROUGH_DEPTH: f32 = 25.0;
/// The city's blocks: how far apart round the wall and along it, and how
/// wide their streets are.
const BLOCK_ROUND: f32 = layout::BASE_BLOCK_ROUND as f32;
const BLOCK_ALONG: f32 = layout::BASE_BLOCK_ALONG as f32;
const STREET_ROUND: f32 = layout::BASE_STREET_ROUND as f32;
const STREET_ALONG: f32 = layout::BASE_STREET_ALONG as f32;

/// One of the habitat's end walls, seen from inside it: the near one
/// round the airlock's mouth, or the far one round the bay's. Rings of
/// terraces stepping out from the wall toward the middle, windows in their
/// faces, lights along their lips, ribs out to the city's edge.
pub(super) fn end_wall(b: &mut Builder, far: bool) {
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
        (
            if far {
                BAY_RADIUS as f32 + 80.0
            } else {
                THROAT as f32 + 90.0
            },
            60.0,
        ),
        (620.0, 40.0),
        (900.0, 22.0),
        (1180.0, 8.0),
        (HAB_RADIUS as f32, 0.0),
    ];
    let circle = |r: f32| move |_: f32| r;
    let outward = |a: f32| Vec3::new(a.cos(), a.sin(), 0.0);
    // The lip round the hole, lit.
    let (r0, h0) = rings[0];
    band(
        b,
        sides,
        &hole,
        z + sense * h0,
        &circle(r0),
        z + sense * h0,
        &|_| toward,
        part::DARK,
    );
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
    band(
        b,
        sides,
        &hole,
        z,
        &hole,
        z + sense * h0,
        &|a| -outward(a),
        part::ACCENT,
    );
    for k in 0..rings.len() - 1 {
        let (r, h) = rings[k];
        let (rn, hn) = rings[k + 1];
        // The step's face, out toward the city, and the terrace beyond it.
        band(
            b,
            sides,
            &circle(r),
            z + sense * h,
            &circle(r),
            z + sense * hn,
            &outward,
            part::WINDOWS,
        );
        // The terrace: a city's worth of windows in the wall itself.
        band(
            b,
            sides,
            &circle(r),
            z + sense * hn,
            &circle(rn),
            z + sense * hn,
            &|_| toward,
            part::WINDOWS,
        );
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
            b.facing(
                [
                    at(r, -1.0, zt),
                    at(rn, -1.0, zt),
                    at(rn, 1.0, zt),
                    at(r, 1.0, zt),
                ],
                toward,
                parts::SUN,
            );
            if h > hn {
                let out = Vec3::new(t.cos(), t.sin(), 0.0);
                let zr = |hh: f32| z + sense * hh;
                b.facing(
                    [
                        at(r + 0.7, -1.0, zr(h)),
                        at(r + 0.7, 1.0, zr(h)),
                        at(r + 0.7, 1.0, zr(hn)),
                        at(r + 0.7, -1.0, zr(hn)),
                    ],
                    out,
                    parts::SUN,
                );
            }
        }
    }
    // Ribs from the terraces out to the city, either side of each trough.
    let ribs = troughs
        .iter()
        .flat_map(|&t| [t - 0.16, t + 0.16])
        .collect::<Vec<_>>();
    for &a in &ribs {
        let r = Vec3::new(a.cos(), a.sin(), 0.0);
        let from = r * rings[1].0 + Vec3::Z * (z + sense * rings[1].1);
        let to = r * (HAB_RADIUS as f32 - 5.0) + Vec3::Z * z;
        b.girder(from, to, 24.0, 40.0, toward, part::ACCENT, part::HULL);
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
            let tall =
                18.0 + 120.0 * hash(seed, 2, 9).powi(2) * (1.0 - 0.5 * (k as f32 - 1.0) / 2.0);
            let wide = 45.0 + 30.0 * hash(seed, 3, 9);
            let deep = depth * (0.6 + 0.4 * hash(seed, 4, 9));
            let rc = ring_r + (hash(seed, 5, 9) - 0.5) * (rn - r - deep - 20.0).max(0.0);
            let (z0, z1) = (z + sense * (hn - 2.0), z + sense * (hn + tall));
            let at = |dr: f32, dt: f32, zz: f32| round(rc + dr, a + dt / (rc + dr), zz);
            let foot = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)]
                .map(|(x, y)| (x * deep, y * wide));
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
            b.tone = 205 + (hash(seed, 6, 9) * 44.0) as u8;
            b.hexa(c, parts::FACADE, parts::ROOF, false);
        }
    }
    b.tone = 255;
}

/// A hash of a few numbers, 0..1.
fn hash(a: u32, b: u32, c: u32) -> f32 {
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
#[allow(clippy::too_many_arguments)]
fn storey(b: &mut Builder, s: f32, z: f32, w: f32, d: f32, h0: f32, h1: f32, wall: u8, roof: u8) {
    frustum(b, s, z, (w, d), (w, d), h0, h1, wall, roof);
}

/// A storey narrowing from `bottom` (round, along) to `top`: a tapering
/// shaft, or a crown.
#[allow(clippy::too_many_arguments)]
fn frustum(
    b: &mut Builder,
    s: f32,
    z: f32,
    bottom: (f32, f32),
    top: (f32, f32),
    h0: f32,
    h1: f32,
    wall: u8,
    roof: u8,
) {
    let at = |(w, d): (f32, f32), h: f32| {
        [(-w, -d), (w, -d), (w, d), (-w, d)].map(|(x, y)| city_at(s + x * 0.5, z + y * 0.5, h))
    };
    let (lo, hi) = (at(bottom, h0), at(top, h1));
    b.hexa(
        [lo[0], lo[1], lo[2], lo[3], hi[0], hi[1], hi[2], hi[3]],
        wall,
        roof,
        false,
    );
}

/// A round tower's storey: `sides` flat faces round (`s`, `z`), its
/// radius `r0` at the bottom, `r1` at the top.
#[allow(clippy::too_many_arguments)]
fn prism(
    b: &mut Builder,
    s: f32,
    z: f32,
    (r0, r1): (f32, f32),
    sides: usize,
    h0: f32,
    h1: f32,
    wall: u8,
    roof: u8,
) {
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
        b.facing(q, out, wall);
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
pub(super) fn city(b: &mut Builder, variant: u32, lod: u32) {
    let r = HAB_RADIUS as f32;
    let edge = r * PI / 3.0;
    let city_edge = edge - TROUGH;
    let length = CITY_LENGTH;
    // The ground: the curved wall, a column every 2 degrees.
    let columns = 58;
    let rows = 6;
    b.tone = 0;
    for i in 0..columns {
        let s0 = -city_edge + 2.0 * city_edge * i as f32 / columns as f32;
        let s1 = -city_edge + 2.0 * city_edge * (i + 1) as f32 / columns as f32;
        for j in 0..rows {
            let z0 = length * j as f32 / rows as f32;
            let z1 = length * (j + 1) as f32 / rows as f32;
            let q = [
                city_at(s0, z0, 0.0),
                city_at(s1, z0, 0.0),
                city_at(s1, z1, 0.0),
                city_at(s0, z1, 0.0),
            ];
            let n = q.map(|p| -Vec3::new(p.x, p.y, 0.0).normalize());
            b.quad(q, n, parts::STREET);
        }
    }
    // Half a trough either side: its wall down, its floor of light.
    b.tone = 255;
    for sense in [-1.0f32, 1.0] {
        let s_lip = sense * city_edge;
        let s_end = sense * edge;
        let wall = [
            city_at(s_lip, 0.0, 0.0),
            city_at(s_lip, length, 0.0),
            city_at(s_lip, length, -TROUGH_DEPTH),
            city_at(s_lip, 0.0, -TROUGH_DEPTH),
        ];
        let toward = city_at(s_end, length * 0.5, -TROUGH_DEPTH * 0.5)
            - city_at(s_lip, length * 0.5, -TROUGH_DEPTH * 0.5);
        b.facing(wall, toward, part::DARK);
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
                    b.tone = if kind < 0.04 { 201 } else { 202 };
                    let q = [
                        city_at(s - w * 0.5, z - d * 0.5, 0.3),
                        city_at(s + w * 0.5, z - d * 0.5, 0.3),
                        city_at(s + w * 0.5, z + d * 0.5, 0.3),
                        city_at(s - w * 0.5, z + d * 0.5, 0.3),
                    ];
                    let n = q.map(|p| -Vec3::new(p.x, p.y, 0.0).normalize());
                    b.quad(q, n, parts::STREET);
                }
                continue;
            }
            if !tall {
                // Low blocks round a court.
                if lod == 1 {
                    b.tone = (hash(seed, 5, 1) * 200.0) as u8;
                    storey(
                        b,
                        s,
                        z,
                        w,
                        d,
                        -3.0,
                        10.0 + 22.0 * hash(seed, 13, 2).powi(2),
                        parts::FACADE,
                        parts::ROOF,
                    );
                    continue;
                }
                // Round a court, buildings of their own height and build
                // (two along each long side); some blocks one hall instead.
                let h = 12.0 + 30.0 * hash(seed, 13, 2).powi(2);
                if hash(seed, 83, 18) < 0.15 {
                    b.tone = (hash(seed, 17, 3) * 200.0) as u8;
                    storey(
                        b,
                        s,
                        z,
                        w - 6.0,
                        d - 6.0,
                        -3.0,
                        h * 0.6,
                        parts::FACADE,
                        parts::ROOF,
                    );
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
                    b.tone = (hash(seed, 17 + k as u32, 3) * 200.0) as u8;
                    let hk = h * (0.5 + 0.9 * hash(seed, 23 + k as u32, 4));
                    storey(
                        b,
                        cs,
                        cz,
                        cw - 1.0,
                        cd - 1.0,
                        -3.0,
                        hk,
                        parts::FACADE,
                        parts::ROOF,
                    );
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
                b.tone = (hash(lot, 29, 5) * 200.0) as u8;
                let h = height * (0.55 + 0.6 * hash(lot, 31, 6));
                let inset = 0.82 + 0.1 * hash(lot, 37, 7);
                let (fw, fd) = (lw * inset - 4.0, ld * inset - 4.0);
                if lod == 1 {
                    storey(b, ls, lz, fw, fd, -3.0, h, parts::FACADE, parts::ROOF);
                    continue;
                }
                // A podium, then the tower in one of its forms.
                let podium = 8.0 + 8.0 * hash(lot, 41, 8);
                storey(
                    b,
                    ls,
                    lz,
                    lw - 4.0,
                    ld - 4.0,
                    -3.0,
                    podium,
                    parts::FACADE,
                    parts::ROOF,
                );
                let form = hash(lot, 61, 13);
                let mut top_at = (ls, lz);
                let mut bottom = podium;
                let (mut sw, mut sd) = (fw * 0.85, fd * 0.85);
                if form < 0.36 {
                    // Up to three stages, each stepped in.
                    let stages = if h > 120.0 {
                        3
                    } else if h > 60.0 {
                        2
                    } else {
                        1
                    };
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
                    prism(
                        b,
                        ls,
                        lz,
                        (r, r * taper),
                        sides,
                        bottom,
                        drum,
                        parts::FACADE,
                        parts::ROOF,
                    );
                    prism(
                        b,
                        ls,
                        lz,
                        (r * taper * 0.7, r * taper * 0.6),
                        sides,
                        drum,
                        h,
                        parts::FACADE,
                        parts::ROOF,
                    );
                    bottom = h;
                    sw = r * taper;
                    sd = r * taper;
                } else if form < 0.72 {
                    // A slab: thin one way, its top sloping in.
                    let (tw, td) = if hash(lot, 73, 16) < 0.5 {
                        (sw, sd * 0.42)
                    } else {
                        (sw * 0.42, sd)
                    };
                    let shoulder = bottom + (h - bottom) * 0.9;
                    storey(
                        b,
                        ls,
                        lz,
                        tw,
                        td,
                        bottom,
                        shoulder,
                        parts::FACADE,
                        parts::ROOF,
                    );
                    frustum(
                        b,
                        ls,
                        lz,
                        (tw, td),
                        (tw * 0.6, td * 0.8),
                        shoulder,
                        h,
                        parts::FACADE,
                        parts::ROOF,
                    );
                    bottom = h;
                    sw = tw * 0.6;
                    sd = td * 0.8;
                } else if form < 0.88 {
                    // A shaft and a crown narrowing to a spire.
                    let crown = bottom + (h - bottom) * 0.82;
                    storey(b, ls, lz, sw, sd, bottom, crown, parts::FACADE, parts::ROOF);
                    frustum(
                        b,
                        ls,
                        lz,
                        (sw, sd),
                        (sw * 0.45, sd * 0.45),
                        crown,
                        h,
                        parts::FACADE,
                        parts::ROOF,
                    );
                    frustum(
                        b,
                        ls,
                        lz,
                        (sw * 0.2, sd * 0.2),
                        (0.6, 0.6),
                        h,
                        h + (h - crown) * 0.8,
                        part::ACCENT,
                        part::ACCENT,
                    );
                    bottom = h;
                    sw *= 0.45;
                    sd *= 0.45;
                } else {
                    // Twins, a bridge between them two thirds up.
                    let along_s = sw >= sd;
                    let (tw, td) = if along_s {
                        (sw * 0.38, sd)
                    } else {
                        (sw, sd * 0.38)
                    };
                    let off = if along_s {
                        (sw * 0.31, 0.0)
                    } else {
                        (0.0, sd * 0.31)
                    };
                    let h2 = h * (0.8 + 0.15 * hash(lot, 79, 17));
                    storey(
                        b,
                        ls - off.0,
                        lz - off.1,
                        tw,
                        td,
                        bottom,
                        h,
                        parts::FACADE,
                        parts::ROOF,
                    );
                    storey(
                        b,
                        ls + off.0,
                        lz + off.1,
                        tw,
                        td,
                        bottom,
                        h2,
                        parts::FACADE,
                        parts::ROOF,
                    );
                    let bridge = bottom + (h2 - bottom) * 0.66;
                    let (bw, bd) = if along_s {
                        (sw * 0.3, td * 0.35)
                    } else {
                        (tw * 0.35, sd * 0.3)
                    };
                    storey(
                        b,
                        ls,
                        lz,
                        bw,
                        bd,
                        bridge,
                        bridge + 8.0,
                        parts::FACADE,
                        parts::ROOF,
                    );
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
                b.tone = 255;
                storey(
                    b,
                    ls,
                    lz,
                    sw * 0.6,
                    sd * 0.5,
                    bottom,
                    bottom + plant,
                    part::DARK,
                    part::DARK,
                );
                if h > 110.0 {
                    let mast = 12.0 + 25.0 * hash(lot, 59, 12);
                    storey(
                        b,
                        ls,
                        lz,
                        1.4,
                        1.4,
                        bottom + plant,
                        bottom + plant + mast,
                        part::DARK,
                        part::DARK,
                    );
                    storey(
                        b,
                        ls,
                        lz,
                        2.4,
                        2.4,
                        bottom + plant + mast,
                        bottom + plant + mast + 2.4,
                        parts::BEACON,
                        parts::BEACON,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{build, piece};
    use super::*;

    #[test]
    fn the_far_level_of_detail_is_far_lighter() {
        for v in 0..CITY_VARIANTS {
            let near = build(piece::CITY + 2 * v).indices.len();
            let far = build(piece::CITY + 2 * v + 1).indices.len();
            assert!(far * 2 < near, "variant {v}: {far} against {near}");
        }
    }

    #[test]
    fn the_city_stays_inside_the_habitat() {
        for p in piece::CITY..piece::ORBIT_STATION {
            for v in build(p).vertices {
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
