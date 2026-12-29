//! The Nautilus's salon, after Captain Nemo's in *Twenty Thousand Leagues*:
//! a long room panelled in dark wood under a coffered ceiling, crimson
//! damask on its walls above the wainscot, a parquet floor with a carpet
//! down it, lit by frosted globes on brass rods. Its great window is in the
//! port wall, a round one in each end wall; each is set in a carved wooden
//! surround with a riveted brass ring. Along the starboard wall the organ
//! stands between two cases of books; by the window, the brass instruments
//! the captain reads his boat by and a cabinet of shells and coral; a divan
//! under two paintings; a round table with a globe; and down the middle the
//! great clam of the fountain.
//!
//! It is drawn only while the eye is off the glass, crossing the room
//! between two windows (`helm::windows`): it rides with the hull, so it is
//! laid out afresh each frame in the hull's frame, and its textures are
//! carried in each part's own space, not the world's. Its light is its own:
//! the vertex shader gives whatever stands inside the room the globes' warm
//! light and the windows' blue rather than the sea's (`salon_light` in
//! `scene.wesl`), and the snow is kept out of it.

use super::*;

/// The room's walls, in the hull's frame from its middle: along toward the
/// bow, across toward port, and up.
pub const FORE: f32 = 0.40;
pub const AFT: f32 = -0.40;
pub const PORT: f32 = 0.125;
pub const STARBOARD: f32 = -0.15;
pub const FLOOR: f32 = -0.095;
pub const CEILING: f32 = 0.115;
/// The end windows' middle, across: the room's.
pub const WINDOW_ACROSS: f32 = 0.5 * (PORT + STARBOARD);
/// The windows' radii, and the end windows' height (the port window's
/// middle is the hull's, where the eye always looked out from).
const GREAT: f32 = 0.075;
const ROUND: f32 = 0.06;
/// The wainscot's top and the cornice.
const DADO: f32 = -0.02;

/// The room's middle and its half extents, along, up and across.
const MIDDLE: [f32; 3] = [0.0, WINDOW_ACROSS, 0.5 * (FLOOR + CEILING)];
const HALF: [f32; 3] = [FORE, 0.5 * (CEILING - FLOOR), 0.5 * (PORT - STARBOARD)];

const WOOD: [f32; 3] = [0.30, 0.17, 0.09];
const DARK_WOOD: [f32; 3] = [0.17, 0.09, 0.05];
const DAMASK: [f32; 3] = [0.42, 0.07, 0.06];
const BRASS: [f32; 3] = [0.80, 0.58, 0.26];
const GILT: [f32; 3] = [0.75, 0.56, 0.22];
const VELVET: [f32; 3] = [0.36, 0.05, 0.06];
const PEARL: [f32; 3] = [0.86, 0.82, 0.76];

/// The hull's frame in the world, from the pose.
struct Room {
    middle: [f32; 3],
    nose: [f32; 3],
    up: [f32; 3],
    port: [f32; 3],
}

impl Room {
    fn of(pose: &Pose) -> Self {
        let [middle, nose, up, port] = pose.hull;
        Self {
            middle,
            nose,
            up,
            port,
        }
    }

    /// A point (along, across, up) of the hull's frame in the world.
    fn at(&self, [a, c, y]: [f32; 3]) -> [f32; 3] {
        [0, 1, 2].map(|i| self.middle[i] + a * self.nose[i] + c * self.port[i] + y * self.up[i])
    }

    /// A direction (along, across, up) of the hull's frame in the world.
    fn dir(&self, [a, c, y]: [f32; 3]) -> [f32; 3] {
        [0, 1, 2].map(|i| a * self.nose[i] + c * self.port[i] + y * self.up[i])
    }

    /// A model at `centre` with its own x along `x` and y along `y`
    /// (directions in the hull's frame, square to each other), scaled by
    /// `half`: right-handed, so no face turns inside out.
    fn rows(&self, centre: [f32; 3], x: [f32; 3], y: [f32; 3], half: [f32; 3]) -> [[f32; 4]; 3] {
        let (x, y) = (norm(self.dir(x)), norm(self.dir(y)));
        let z = cross(x, y);
        let p = self.at(centre);
        let mut rows = [[0.0; 4]; 3];
        for r in 0..3 {
            rows[r] = [x[r] * half[0], y[r] * half[1], z[r] * half[2], p[r]];
        }
        rows
    }
}

/// Along, across and up, as directions.
const ALONG: [f32; 3] = [1.0, 0.0, 0.0];
const ACROSS: [f32; 3] = [0.0, 1.0, 0.0];
const UP: [f32; 3] = [0.0, 0.0, 1.0];

/// The room's frame and extents for the shader (`Globals::salon`), which
/// keeps the water's light, haze, snow and bubbles out of it: its middle,
/// with whether it is drawn; then its along, up and across directions with
/// their half extents.
pub fn globals(pose: &Pose) -> [[f32; 4]; 4] {
    let room = Room::of(pose);
    let v4 = |v: [f32; 3], w: f32| [v[0], v[1], v[2], w];
    [
        v4(room.at(MIDDLE), if pose.indoors { 1.0 } else { 0.0 }),
        v4(room.nose, HALF[0]),
        v4(room.up, HALF[1]),
        v4(room.port, HALF[2]),
    ]
}

/// A part's own texture: [`Tweak::textured`] is in the world's space, which
/// would slide over what rides with the hull.
trait Skin {
    /// `surface` carried in the part's own space, `repeats` times across it.
    fn skin(&mut self, surface: Surface, repeats: f32) -> &mut Self;
    /// `surface` carried in the part's own space, `per` times for each unit
    /// of its longest half extent, so large and small panels share a grain.
    fn paper(&mut self, surface: Surface, per: f32) -> &mut Self;
}

impl Skin for Instance {
    fn skin(&mut self, surface: Surface, repeats: f32) -> &mut Self {
        let longest = self.surface[3];
        self.surface = carried(surface, repeats).unwrap_or_default();
        self.surface[3] = longest;
        self.extra[0] = relief(self.surface);
        self
    }
    fn paper(&mut self, surface: Surface, per: f32) -> &mut Self {
        let longest = self.surface[3];
        self.skin(surface, per * longest)
    }
}

/// The salon, while the eye is in it.
pub fn salon(w: &World, f: &mut Frame) {
    if !w.pose.indoors {
        return;
    }
    let solid: Vec<usize> = f.solid.iter().map(Vec::len).collect();
    let glass: Vec<usize> = f.glass.iter().map(Vec::len).collect();
    let r = &Room::of(&w.pose);
    shell(r, f);
    windows(r, f, w.pose.shutters);
    starboard_wall(r, f);
    port_wall(r, f);
    middle_of_the_room(r, f);
    // Everything just placed is the salon's, lit by its own light in
    // pipelines of its own (`SALON` in `scene.wesl`).
    let lists = f
        .solid
        .iter_mut()
        .zip(solid)
        .chain(f.glass.iter_mut().zip(glass));
    for (list, from) in lists {
        for i in &mut list[from..] {
            i.extra[1] = IN_SALON;
        }
    }
}

/// A flat panel at `centre` facing along `normal`, `half` wide along `x`
/// and the other way in its plane, `thick` thick.
fn panel<'f>(
    r: &Room,
    f: &'f mut Frame,
    centre: [f32; 3],
    [x, normal]: [[f32; 3]; 2],
    half: [f32; 2],
    thick: f32,
    colour: [f32; 3],
) -> &'f mut Instance {
    f.put(
        Model::Box,
        r.rows(centre, x, normal, [half[0], thick, half[1]]),
        colour,
    )
}

/// A box square to the room, `half` along, up and across.
fn block<'f>(
    r: &Room,
    f: &'f mut Frame,
    centre: [f32; 3],
    half: [f32; 3],
    colour: [f32; 3],
) -> &'f mut Instance {
    // Its own x along and y up; z, x by y, is across to port.
    f.put(Model::Box, r.rows(centre, ALONG, UP, half), colour)
}

fn rod<'f>(
    r: &Room,
    f: &'f mut Frame,
    a: [f32; 3],
    b: [f32; 3],
    radius: f32,
    colour: [f32; 3],
) -> &'f mut Instance {
    f.put(Model::Cylinder, between(r.at(a), r.at(b), radius), colour)
}

fn ball<'f>(
    r: &Room,
    f: &'f mut Frame,
    p: [f32; 3],
    radius: f32,
    colour: [f32; 3],
) -> &'f mut Instance {
    f.put(Model::Sphere, r.rows(p, ALONG, UP, [radius; 3]), colour)
}

/// A stretch of wall from `low` to `high`, `half` either side of `centre`
/// along `x`, facing along `normal`: panelled wood under the dado, damask
/// over it.
fn wainscot(
    r: &Room,
    f: &mut Frame,
    centre: [f32; 3],
    axes: [[f32; 3]; 2],
    half: f32,
    [low, high]: [f32; 2],
) {
    let split = DADO.clamp(low, high);
    for (from, to, colour, surface, per) in [
        (low, split, WOOD, Surface::Wood, 14.0),
        (split, high, DAMASK, Surface::Damask, 10.0),
    ] {
        if to - from < 1e-3 {
            continue;
        }
        let p = [centre[0], centre[1], 0.5 * (from + to)];
        panel(r, f, p, axes, [half, 0.5 * (to - from)], 0.004, colour).paper(surface, per);
    }
}

/// Floor, carpet, ceiling and its coffers, and the walls' plain bays.
fn shell(r: &Room, f: &mut Frame) {
    let bays = 8;
    let bay = (FORE - AFT) / bays as f32;
    let width = PORT - STARBOARD;
    let flat = [ALONG, UP];
    for k in 0..bays {
        let a = AFT + (k as f32 + 0.5) * bay;
        // Parquet, and the coffered ceiling.
        let half = [0.5 * bay, 0.5 * width];
        panel(
            r,
            f,
            [a, WINDOW_ACROSS, FLOOR - 0.004],
            flat,
            half,
            0.004,
            [0.40, 0.25, 0.13],
        )
        .paper(Surface::Wood, 30.0);
        panel(
            r,
            f,
            [a, WINDOW_ACROSS, CEILING + 0.004],
            flat,
            half,
            0.004,
            DARK_WOOD,
        )
        .paper(Surface::Wood, 20.0);
        if k > 0 {
            let beam = [AFT + k as f32 * bay, WINDOW_ACROSS, CEILING - 0.006];
            block(r, f, beam, [0.006, 0.006, 0.5 * width], WOOD).skin(Surface::Wood, 4.0);
        }
        // Gilt edging along the coffers.
        for c in [STARBOARD + 0.012, PORT - 0.012] {
            let y = CEILING - 0.003;
            rod(
                r,
                f,
                [a - 0.5 * bay, c, y],
                [a + 0.5 * bay, c, y],
                0.002,
                GILT,
            );
        }
    }
    // The carpet down the middle, its border a darker red.
    panel(
        r,
        f,
        [0.0, WINDOW_ACROSS, FLOOR + 0.001],
        flat,
        [0.30, 0.075],
        0.001,
        [0.20, 0.035, 0.03],
    );
    panel(
        r,
        f,
        [0.0, WINDOW_ACROSS, FLOOR + 0.002],
        flat,
        [0.28, 0.062],
        0.001,
        [0.42, 0.10, 0.06],
    )
    .paper(Surface::Damask, 14.0);
    // The side walls, bay by bay, but where the port window is.
    for k in 0..bays {
        let a = AFT + (k as f32 + 0.5) * bay;
        for c in [STARBOARD - 0.004, PORT + 0.004] {
            if c > 0.0 && a.abs() < GREAT + 0.02 {
                continue;
            }
            wall_bay(r, f, a, c, 0.5 * bay);
        }
    }
    // Over and under the great window.
    let side = GREAT + 0.02;
    let port = [0.0, PORT + 0.004, 0.0];
    wainscot(r, f, port, [ALONG, ACROSS], side, [FLOOR, -side]);
    wainscot(r, f, port, [ALONG, ACROSS], side, [side, CEILING]);
    // The end walls, round their windows.
    for a in [FORE + 0.004, AFT - 0.004] {
        let side = ROUND + 0.017;
        let c0 = WINDOW_ACROSS;
        let end = [ACROSS, ALONG];
        // Either side of the window, floor to ceiling; then over and under
        // it.
        for (from, to) in [(STARBOARD, c0 - side), (c0 + side, PORT)] {
            let half = 0.5 * (to - from);
            wainscot(r, f, [a, from + half, 0.0], end, half, [FLOOR, CEILING]);
        }
        wainscot(r, f, [a, c0, 0.0], end, side, [FLOOR, -side]);
        wainscot(r, f, [a, c0, 0.0], end, side, [side, CEILING]);
    }
}

/// One bay of a side wall: wainscot under damask, a brass rail between,
/// and a pilaster of dark wood at the bay's end.
fn wall_bay(r: &Room, f: &mut Frame, a: f32, c: f32, half: f32) {
    wainscot(r, f, [a, c, 0.0], [ALONG, ACROSS], half, [FLOOR, CEILING]);
    let inward = if c > 0.0 { -0.006 } else { 0.006 };
    let (from, to) = ([a - half, c + inward, DADO], [a + half, c + inward, DADO]);
    rod(r, f, from, to, 0.0025, BRASS);
    let pilaster = [a - half, c + inward, 0.5 * (FLOOR + CEILING)];
    block(
        r,
        f,
        pilaster,
        [0.006, 0.5 * (CEILING - FLOOR), 0.004],
        DARK_WOOD,
    );
}

/// The three windows' surrounds and brass rings.
fn windows(r: &Room, f: &mut Frame, [port, bow, stern]: [f32; 3]) {
    // The great window, in the port wall, facing in.
    let great = ([0.0, PORT, 0.0], ALONG, ACROSS, GREAT, -1.0);
    let fore = ([FORE, WINDOW_ACROSS, 0.0], ACROSS, ALONG, ROUND, -1.0);
    let aft = ([AFT, WINDOW_ACROSS, 0.0], ACROSS, ALONG, ROUND, 1.0);
    for ((centre, x, normal, radius, inward), shut) in [(great, port), (fore, bow), (aft, stern)] {
        porthole(r, f, centre, x, normal, radius, inward);
        shutters(r, f, centre, [x, normal], radius, inward, shut);
    }
}

/// All of the view, as [`sea_shows`] gives it.
pub const WHOLE_VIEW: [f32; 4] = [-1.0, -1.0, 1.0, 1.0];

/// The part of the frame anything outside the salon can show in, as [left,
/// bottom, right, top] of the view's -1 to 1: all of it at the glass; in the
/// salon, a box round what its windows' openings leave between their
/// shutters, or nothing. The walls hide the rest of the sea, so none of it
/// need be drawn.
pub fn sea_shows(pose: &Pose) -> Option<[f32; 4]> {
    if !pose.indoors {
        return Some(WHOLE_VIEW);
    }
    let r = &Room::of(pose);
    let [port, bow, stern] = pose.shutters;
    let mut shows: Option<[f32; 4]> = None;
    for (centre, x, normal, radius, inward, shut) in [
        ([0.0, PORT, 0.0], ALONG, ACROSS, GREAT, -1.0, port),
        ([FORE, WINDOW_ACROSS, 0.0], ACROSS, ALONG, ROUND, -1.0, bow),
        ([AFT, WINDOW_ACROSS, 0.0], ACROSS, ALONG, ROUND, 1.0, stern),
    ] {
        if shut >= 1.0 {
            continue;
        }
        // How far into the room from the window's wall the eye is: up
        // against it, or through it, the near plane cuts the wall away.
        let wall = r.at(centre);
        let facing = r.dir(normal);
        let from = (0..3)
            .map(|i| (pose.pos[i] - wall[i]) * facing[i])
            .sum::<f32>()
            * inward;
        if from < 0.08 {
            return Some(WHOLE_VIEW);
        }
        // Through the carved surround's opening (`porthole`), and between
        // the leaves outside it (`shutters`).
        let edge = radius * 1.04;
        let gap = (radius + 0.03) * (1.0 - shut);
        let Some(hole) = seen(r, pose, centre, x, [edge, edge]) else {
            continue;
        };
        let beyond = [0, 1, 2].map(|i| centre[i] - normal[i] * 0.009 * inward);
        let Some(leaves) = seen(r, pose, beyond, x, [gap, radius + 0.03]) else {
            continue;
        };
        let both = [
            hole[0].max(leaves[0]),
            hole[1].max(leaves[1]),
            hole[2].min(leaves[2]),
            hole[3].min(leaves[3]),
        ];
        if both[0] >= both[2] || both[1] >= both[3] {
            continue;
        }
        shows = Some(shows.map_or(both, |s| {
            [
                s[0].min(both[0]),
                s[1].min(both[1]),
                s[2].max(both[2]),
                s[3].max(both[3]),
            ]
        }));
    }
    shows
}

/// Points of the view that look out of a window, through its opening and
/// between its shutters, traced one by one: what [`sea_shows`] must hold.
#[cfg(test)]
pub fn sights(pose: &Pose) -> Vec<[f32; 2]> {
    let r = &Room::of(pose);
    let [port, bow, stern] = pose.shutters;
    // The eye in the hull's frame.
    let off = [0, 1, 2].map(|i| pose.pos[i] - r.middle[i]);
    let along = |v: [f32; 3]| (0..3).map(|i| off[i] * v[i]).sum::<f32>();
    let eye = [along(r.nose), along(r.port), along(r.up)];
    let mut points = Vec::new();
    for (centre, x, normal, radius, inward, shut) in [
        ([0.0, PORT, 0.0], 0, 1, GREAT, -1.0, port),
        ([FORE, WINDOW_ACROSS, 0.0], 1, 0, ROUND, -1.0, bow),
        ([AFT, WINDOW_ACROSS, 0.0], 1, 0, ROUND, 1.0, stern),
    ] {
        // The leaves' inner faces are 9 thousandths outside the wall's.
        let leaves = centre[normal] - 0.009 * inward;
        for u in -12..=12 {
            for v in -12..=12 {
                let (u, v) = (u as f32 / 12.0, v as f32 / 12.0);
                if u.hypot(v) > 1.0 {
                    continue;
                }
                let mut p = centre;
                p[x] += u * radius;
                p[2] += v * radius;
                // On to the leaves, and between them.
                let t = (leaves - eye[normal]) / (p[normal] - eye[normal]);
                let across = eye[x] + (p[x] - eye[x]) * t - centre[x];
                if across.abs() >= (radius + 0.03) * (1.0 - shut) {
                    continue;
                }
                let p = r.at(p);
                let [a, b, z] = pose
                    .basis
                    .map(|axis| (0..3).map(|i| (p[i] - pose.pos[i]) * axis[i]).sum::<f32>());
                let at = [a / (z * pose.view), b / (z * pose.view)];
                if z > 0.0 && at.iter().all(|v| v.abs() < 1.0) {
                    points.push(at);
                }
            }
        }
    }
    points
}

/// The box on the view round an upright rectangle in the room, `half` wide
/// along `x` and tall, or none out of view.
fn seen(r: &Room, pose: &Pose, centre: [f32; 3], x: [f32; 3], half: [f32; 2]) -> Option<[f32; 4]> {
    let corners = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|[u, v]| {
        let p = r.at([0, 1, 2].map(|i| centre[i] + x[i] * u * half[0] + UP[i] * v * half[1]));
        pose.basis
            .map(|axis| (0..3).map(|i| (p[i] - pose.pos[i]) * axis[i]).sum::<f32>())
    });
    // Cut off just ahead of the eye, so what is left can be projected.
    const AHEAD: f32 = 1e-3;
    let mut shown: Option<[f32; 4]> = None;
    let mut take = |[a, b, z]: [f32; 3]| {
        let p = [a / (z * pose.view), b / (z * pose.view)];
        let s = shown.get_or_insert([p[0], p[1], p[0], p[1]]);
        *s = [
            s[0].min(p[0]),
            s[1].min(p[1]),
            s[2].max(p[0]),
            s[3].max(p[1]),
        ];
    };
    for (k, a) in corners.iter().enumerate() {
        let b = corners[(k + 1) % 4];
        if a[2] >= AHEAD {
            take(*a);
        }
        if (a[2] >= AHEAD) != (b[2] >= AHEAD) {
            let t = (AHEAD - a[2]) / (b[2] - a[2]);
            let mut cut = [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t);
            cut[2] = AHEAD;
            take(cut);
        }
    }
    let s = shown?;
    let s = [s[0].max(-1.0), s[1].max(-1.0), s[2].min(1.0), s[3].min(1.0)];
    (s[0] < s[2] && s[1] < s[3]).then_some(s)
}

/// A window's iron shutters, `shut` of the way closed: two leaves outside
/// the glass, meeting in its middle, that slide apart behind the wall.
fn shutters(
    r: &Room,
    f: &mut Frame,
    centre: [f32; 3],
    [x, normal]: [[f32; 3]; 2],
    radius: f32,
    inward: f32,
    shut: f32,
) {
    if shut <= 0.0 {
        return;
    }
    let (wide, high) = (0.5 * (radius + 0.03), radius + 0.03);
    for side in [-1.0, 1.0] {
        let slide = side * wide * (1.0 + 2.0 * (1.0 - shut));
        let p = [0, 1, 2].map(|i| centre[i] + x[i] * slide - normal[i] * 0.012 * inward);
        panel(
            r,
            f,
            p,
            [x, normal],
            [wide, high],
            0.003,
            [0.16, 0.15, 0.14],
        )
        .material(material::COPPER)
        .skin(Surface::Copper, 2.0);
        // Its ribs, riveted across.
        for y in [-0.6, 0.0, 0.6] {
            let q = [0, 1, 2].map(|i| p[i] + UP[i] * y * high + normal[i] * 0.004 * inward);
            panel(
                r,
                f,
                q,
                [x, normal],
                [wide * 0.96, 0.006],
                0.002,
                [0.22, 0.20, 0.18],
            )
            .material(material::COPPER);
        }
    }
}

/// A round window of `radius` at `centre` in a wall whose plane holds `x`
/// and up, its normal `normal`, the room on the `inward` side of it: a
/// carved surround, square outside and round within, a brass ring, its
/// rivets, and the lamps either side.
fn porthole(
    r: &Room,
    f: &mut Frame,
    centre: [f32; 3],
    x: [f32; 3],
    normal: [f32; 3],
    radius: f32,
    inward: f32,
) {
    let off = |p: [f32; 3], d: f32| [0, 1, 2].map(|i| p[i] + normal[i] * d * inward);
    let point = |angle: f32, rad: f32, d: f32| {
        let (s, c) = angle.sin_cos();
        off(
            [0, 1, 2].map(|i| centre[i] + x[i] * c * rad + UP[i] * s * rad),
            d,
        )
    };
    // The surround: segments from the opening out past the corners of the
    // square the wall leaves, standing a little proud of it.
    let n = 16;
    let outer = (radius + 0.017) * 1.5;
    let mid = 0.5 * (radius + outer);
    let tangent = outer * (std::f32::consts::PI / n as f32).tan() * 1.05;
    for k in 0..n {
        let angle = k as f32 / n as f32 * TAU;
        let (s, c) = angle.sin_cos();
        let radial = [0, 1, 2].map(|i| x[i] * c + UP[i] * s);
        let p = point(angle, mid, 0.006);
        let i = f.put(
            Model::Box,
            r.rows(p, radial, normal, [0.5 * (outer - radius), 0.006, tangent]),
            WOOD,
        );
        i.skin(Surface::Wood, 3.0);
    }
    // The brass ring, and its rivets.
    let m = 24;
    for k in 0..m {
        let (a0, a1) = (k as f32 / m as f32 * TAU, (k + 1) as f32 / m as f32 * TAU);
        rod(
            r,
            f,
            point(a0, radius + 0.003, 0.013),
            point(a1, radius + 0.003, 0.013),
            0.005,
            BRASS,
        )
        .material(material::COPPER);
    }
    for k in 0..12 {
        let angle = (k as f32 + 0.5) / 12.0 * TAU;
        ball(r, f, point(angle, radius + 0.013, 0.015), 0.0028, BRASS).material(material::COPPER);
    }
    // A lamp either side: a frosted globe on a brass arm.
    for side in [-1.0, 1.0] {
        let foot = point(0.0, side * (radius + 0.035), 0.012);
        let foot = [0, 1, 2].map(|i| foot[i] + UP[i] * 0.02);
        let globe = off([0, 1, 2].map(|i| foot[i] + UP[i] * 0.022), 0.012);
        rod(r, f, foot, globe, 0.0022, BRASS);
        f.glass(
            Model::Sphere,
            r.rows(globe, ALONG, UP, [0.008; 3]),
            [0.45, 0.36, 0.24],
        )
        .glowing(0.6);
    }
}

/// The organ between two cases of books.
fn starboard_wall(r: &Room, f: &mut Frame) {
    let wall = STARBOARD;
    // The organ's case and its console.
    let depth = 0.045;
    block(
        r,
        f,
        [0.0, wall + 0.5 * depth, 0.5 * (FLOOR - 0.035)],
        [0.10, 0.5 * (-0.035 - FLOOR), 0.5 * depth],
        DARK_WOOD,
    )
    .skin(Surface::Wood, 4.0);
    block(
        r,
        f,
        [0.0, wall + depth + 0.008, -0.030],
        [0.075, 0.004, 0.012],
        [0.82, 0.80, 0.72],
    );
    block(
        r,
        f,
        [0.0, wall + depth + 0.004, -0.024],
        [0.075, 0.003, 0.006],
        [0.04, 0.03, 0.03],
    );
    // The music rest.
    panel(
        r,
        f,
        [0.0, wall + depth - 0.006, -0.005],
        [ALONG, [0.0, 0.6, 0.8]],
        [0.05, 0.012],
        0.002,
        DARK_WOOD,
    );
    // Its pipes, tallest in the middle, in a carved frame.
    let pipes = 17;
    for k in 0..pipes {
        let u = (k as f32 / (pipes - 1) as f32) * 2.0 - 1.0;
        let a = u * 0.09;
        let tall = 0.05 + 0.07 * (1.0 - u * u);
        let c = wall + 0.015;
        rod(r, f, [a, c, -0.035], [a, c, -0.035 + tall], 0.0055, BRASS).material(material::COPPER);
        // The mouth, a dark notch.
        block(
            r,
            f,
            [a, c + 0.0055, -0.020],
            [0.0035, 0.003, 0.0006],
            [0.05, 0.03, 0.02],
        );
    }
    block(
        r,
        f,
        [0.0, wall + 0.012, 0.095],
        [0.105, 0.010, 0.012],
        DARK_WOOD,
    )
    .skin(Surface::Wood, 4.0);
    // A bookcase either side.
    for (from, to) in [(AFT + 0.03, -0.13), (0.13, FORE - 0.03)] {
        bookcase(r, f, from, to, wall);
    }
}

fn bookcase(r: &Room, f: &mut Frame, from: f32, to: f32, wall: f32) {
    let depth = 0.032;
    let mid = 0.5 * (from + to);
    let half = 0.5 * (to - from);
    let (low, high) = (FLOOR, 0.085);
    // Back, sides and top.
    panel(
        r,
        f,
        [mid, wall + 0.002, 0.5 * (low + high)],
        [ALONG, ACROSS],
        [half, 0.5 * (high - low)],
        0.002,
        DARK_WOOD,
    )
    .paper(Surface::Wood, 12.0);
    for a in [from, to] {
        block(
            r,
            f,
            [a, wall + 0.5 * depth, 0.5 * (low + high)],
            [0.004, 0.5 * (high - low), 0.5 * depth],
            WOOD,
        )
        .skin(Surface::Wood, 4.0);
    }
    block(
        r,
        f,
        [mid, wall + 0.5 * depth + 0.002, high + 0.006],
        [half + 0.008, 0.006, 0.5 * depth + 0.004],
        WOOD,
    )
    .skin(Surface::Wood, 4.0);
    let shelves = [low + 0.012, -0.030, 0.008, 0.046];
    const SPINES: [[f32; 3]; 7] = [
        [0.36, 0.06, 0.05],
        [0.08, 0.20, 0.10],
        [0.07, 0.09, 0.24],
        [0.45, 0.30, 0.14],
        [0.10, 0.07, 0.05],
        [0.50, 0.38, 0.22],
        [0.25, 0.08, 0.14],
    ];
    let salt = (from * 1000.0) as i32;
    for (row, &y) in shelves.iter().enumerate() {
        block(
            r,
            f,
            [mid, wall + 0.5 * depth, y - 0.003],
            [half, 0.003, 0.5 * depth],
            WOOD,
        );
        if row + 1 == shelves.len() {
            continue;
        }
        // Its books, shoulder to shoulder, some leaning.
        let room = shelves[row + 1] - y - 0.009;
        let mut a = from + 0.006;
        let mut k = 0;
        while a < to - 0.012 {
            let h = hash(k, row as i32, 1950u32.wrapping_add(salt as u32));
            let wide = 0.004 + 0.004 * hash(k, row as i32, 1951);
            let tall = room * (0.72 + 0.26 * hash(k, row as i32, 1952));
            let colour = SPINES[(h * SPINES.len() as f32) as usize % SPINES.len()];
            let deep = 0.5 * depth - 0.004;
            block(
                r,
                f,
                [a + 0.5 * wide, wall + 0.004 + deep, y + 0.5 * tall],
                [0.5 * wide, 0.5 * tall, deep],
                colour,
            );
            // A gilt band across some spines.
            if h > 0.55 {
                block(
                    r,
                    f,
                    [a + 0.5 * wide, wall + 0.0045 + 2.0 * deep, y + 0.72 * tall],
                    [0.5 * wide + 0.0003, 0.0015, 0.0006],
                    GILT,
                );
            }
            a += wide + 0.0008;
            k += 1;
            // Now and then a gap, a few volumes out.
            if hash(k, row as i32, 1953) > 0.93 {
                a += 0.015;
            }
        }
    }
}

/// The instruments, the cabinet of curiosities, the divan and its
/// paintings.
fn port_wall(r: &Room, f: &mut Frame) {
    let wall = PORT;
    // The instruments: manometer, compass, log and clock, on a panel.
    panel(
        r,
        f,
        [0.185, wall - 0.002, 0.035],
        [ALONG, ACROSS],
        [0.045, 0.040],
        0.003,
        DARK_WOOD,
    )
    .paper(Surface::Wood, 6.0);
    for (k, (a, y)) in [
        (0.162, 0.055),
        (0.208, 0.055),
        (0.162, 0.012),
        (0.208, 0.012),
    ]
    .iter()
    .enumerate()
    {
        let face = [*a, wall - 0.006, *y];
        f.put(
            Model::Cylinder,
            r.rows(face, ALONG, [0.0, -1.0, 0.0], [0.017, 0.004, 0.017]),
            BRASS,
        )
        .material(material::COPPER);
        f.put(
            Model::Cylinder,
            r.rows(
                [*a, wall - 0.0101, *y],
                ALONG,
                [0.0, -1.0, 0.0],
                [0.0145, 0.0005, 0.0145],
            ),
            [0.86, 0.83, 0.74],
        );
        // The needle.
        let turn = 0.8 + 1.7 * k as f32;
        let (s, c) = turn.sin_cos();
        let hub = [*a, wall - 0.0112, *y];
        let tip = [*a + 0.012 * c, wall - 0.0112, *y + 0.012 * s];
        rod(r, f, hub, tip, 0.0009, [0.08, 0.05, 0.04]);
        ball(r, f, hub, 0.0018, BRASS);
    }
    // The cabinet of curiosities: a glass case on a cabinet.
    let (a0, a1) = (0.255, FORE - 0.03);
    let am = 0.5 * (a0 + a1);
    let ha = 0.5 * (a1 - a0);
    let deep = 0.035;
    block(
        r,
        f,
        [am, wall - 0.5 * deep, 0.5 * (FLOOR - 0.03)],
        [ha, 0.5 * (-0.03 - FLOOR), 0.5 * deep],
        DARK_WOOD,
    )
    .skin(Surface::Wood, 4.0);
    f.glass(
        Model::Box,
        r.rows(
            [am, wall - 0.5 * deep, 0.025],
            ALONG,
            UP,
            [ha, 0.055, 0.5 * deep],
        ),
        [0.10, 0.12, 0.12],
    )
    .glowing(0.03);
    for y in [-0.03, 0.08] {
        rod(
            r,
            f,
            [a0, wall - deep, y],
            [a1, wall - deep, y],
            0.0018,
            BRASS,
        );
    }
    // Shells, coral and a crystal on its shelves.
    let curios = [
        (Model::Shell, 0.270, -0.022, 0.012, [0.88, 0.72, 0.62]),
        (Model::Star, 0.300, -0.026, 0.010, [0.80, 0.36, 0.18]),
        (Model::Coral, 0.330, -0.030, 0.022, [0.85, 0.30, 0.28]),
        (Model::Shell, 0.355, -0.022, 0.010, PEARL),
        (Model::Crystal, 0.285, 0.024, 0.016, [0.62, 0.45, 0.85]),
        (Model::Fan, 0.335, 0.020, 0.020, [0.80, 0.55, 0.20]),
    ];
    for (model, a, y, size, colour) in curios {
        f.put(
            model,
            r.rows([a, wall - 0.5 * deep, y], ALONG, UP, [size; 3]),
            colour,
        )
        .glowing(0.06);
    }
    block(
        r,
        f,
        [am, wall - 0.5 * deep, 0.022],
        [ha - 0.004, 0.0015, 0.5 * deep - 0.003],
        [0.20, 0.22, 0.22],
    );
    // The divan, crimson velvet, under two paintings.
    let (d0, d1) = (AFT + 0.06, -0.14);
    let dm = 0.5 * (d0 + d1);
    let dh = 0.5 * (d1 - d0);
    let seat = block(
        r,
        f,
        [dm, wall - 0.032, FLOOR + 0.022],
        [dh, 0.012, 0.030],
        VELVET,
    );
    seat.skin(Surface::Damask, 6.0);
    let back = block(
        r,
        f,
        [dm, wall - 0.008, FLOOR + 0.05],
        [dh, 0.025, 0.008],
        VELVET,
    );
    back.skin(Surface::Damask, 6.0);
    for a in [d0, d1] {
        block(
            r,
            f,
            [a, wall - 0.032, FLOOR + 0.03],
            [0.008, 0.02, 0.032],
            DARK_WOOD,
        );
    }
    for (a, tone) in [
        (dm - 0.06, [0.30, 0.38, 0.30]),
        (dm + 0.06, [0.52, 0.40, 0.25]),
    ] {
        picture(r, f, [a, wall - 0.003, 0.055], [0.040, 0.030], tone);
    }
}

/// A painting in a gilt frame: a dim landscape, sky over ground.
fn picture(r: &Room, f: &mut Frame, p: [f32; 3], half: [f32; 2], tone: [f32; 3]) {
    panel(
        r,
        f,
        p,
        [ALONG, ACROSS],
        [half[0] + 0.005, half[1] + 0.005],
        0.003,
        GILT,
    );
    let sky = [p[0], p[1] - 0.0035, p[2] + 0.35 * half[1]];
    panel(
        r,
        f,
        sky,
        [ALONG, ACROSS],
        [half[0], 0.65 * half[1]],
        0.0008,
        [0.55, 0.52, 0.40],
    )
    .paper(Surface::Canvas, 4.0);
    let land = [p[0], p[1] - 0.0035, p[2] - 0.65 * half[1]];
    panel(
        r,
        f,
        land,
        [ALONG, ACROSS],
        [half[0], 0.35 * half[1]],
        0.0008,
        tone,
    )
    .paper(Surface::Canvas, 4.0);
}

/// The fountain's great clam and the table with its globe.
fn middle_of_the_room(r: &Room, f: &mut Frame) {
    // The fountain: a giant clam's valve on a fluted pedestal, a jet
    // rising from it, lit from within.
    let c = WINDOW_ACROSS - 0.02;
    rod(
        r,
        f,
        [0.0, c, FLOOR],
        [0.0, c, -0.065],
        0.014,
        [0.70, 0.66, 0.58],
    )
    .skin(Surface::Marble, 4.0);
    f.put(
        Model::Shell,
        r.rows([0.0, c, -0.064], ALONG, UP, [0.042, 0.030, 0.042]),
        [0.55, 0.52, 0.48],
    )
    .glowing(0.04);
    f.glass(
        Model::Cylinder,
        between(r.at([0.0, c, -0.06]), r.at([0.0, c, -0.02]), 0.0025),
        [0.35, 0.55, 0.60],
    )
    .glowing(0.5);
    f.glass(
        Model::Sphere,
        r.rows([0.0, c, -0.05], ALONG, UP, [0.03, 0.008, 0.03]),
        [0.30, 0.50, 0.55],
    )
    .glowing(0.3);
    // The table and its globe, aft, toward starboard.
    let (a, c) = (-0.24, STARBOARD + 0.075);
    rod(r, f, [a, c, FLOOR], [a, c, -0.06], 0.006, DARK_WOOD);
    f.put(
        Model::Cylinder,
        r.rows([a, c, -0.06], ALONG, UP, [0.038, 0.004, 0.038]),
        WOOD,
    )
    .skin(Surface::Wood, 4.0);
    // A chart spread on it.
    panel(
        r,
        f,
        [a + 0.01, c - 0.01, -0.0555],
        [ALONG, UP],
        [0.018, 0.013],
        0.0005,
        [0.80, 0.74, 0.58],
    );
    rod(
        r,
        f,
        [a - 0.012, c + 0.012, -0.056],
        [a - 0.012, c + 0.012, -0.040],
        0.0015,
        BRASS,
    );
    ball(
        r,
        f,
        [a - 0.012, c + 0.012, -0.026],
        0.014,
        [0.30, 0.40, 0.45],
    )
    .skin(Surface::Canvas, 4.0);
    // The meridian ring round it.
    let ring = 12;
    for k in 0..ring {
        let (a0, a1) = (
            k as f32 / ring as f32 * TAU,
            (k + 1) as f32 / ring as f32 * TAU,
        );
        let p = |t: f32| {
            [
                a - 0.012 + 0.017 * t.cos(),
                c + 0.012,
                -0.026 + 0.017 * t.sin(),
            ]
        };
        rod(r, f, p(a0), p(a1), 0.0012, BRASS);
    }
    // The ceiling's globes, on rods.
    for a in [-0.25, 0.0, 0.25] {
        let top = [a, WINDOW_ACROSS, CEILING];
        let globe = [a, WINDOW_ACROSS, CEILING - 0.024];
        rod(r, f, top, globe, 0.0015, BRASS);
        f.glass(
            Model::Sphere,
            r.rows(globe, ALONG, UP, [0.009; 3]),
            [0.45, 0.36, 0.24],
        )
        .glowing(0.6);
        // The rose it hangs from.
        f.put(
            Model::Cylinder,
            r.rows(
                [a, WINDOW_ACROSS, CEILING - 0.003],
                ALONG,
                UP,
                [0.012, 0.003, 0.012],
            ),
            GILT,
        );
    }
}
