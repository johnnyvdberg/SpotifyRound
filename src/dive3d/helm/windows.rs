//! Which of the salon's windows the voyage is seen from, and the walk across
//! the salon from one to another.
//!
//! The Nautilus has three: the great window on the salon's port side, and a
//! round one in each end wall, looking ahead up the boat's way from the bow
//! end and back down it from the stern end. Every leg of the voyage is seen
//! from one of them. Now and then, as one sea turns into the next, the eye
//! leaves the glass: it draws back into the salon, turns and crosses the
//! room under its lamps, past the organ and the library and the great clam
//! of its fountain, and goes up to another window, from which the next sea
//! is seen. Which, and when, is the visit's own: a pure function of the
//! seed and the way travelled, so the same voyage is always seen the same.
//!
//! As the eye leaves a window its iron shutters close, as the Nautilus's did
//! when its salon went dark, and the next window's open as the eye comes up
//! to it. In between, with all three shut, the sea is not drawn at all, and
//! what the sea keeps off the glass changes from the one window's way to the
//! other's while no one can see it.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use super::super::world::{VIEW, hash, salon};
use crate::voyage::LEG;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    Port,
    Bow,
    Stern,
}

impl Window {
    pub const ALL: [Window; 3] = [Window::Port, Window::Bow, Window::Stern];

    /// How far round from port the window looks, toward the bow. The end
    /// windows look along the boat's way, but a little to port of it, where
    /// the sea's great sights are set beside the track.
    pub fn turn(self) -> f32 {
        match self {
            Window::Port => 0.0,
            Window::Bow => FRAC_PI_2 - QUARTER,
            Window::Stern => -FRAC_PI_2 + QUARTER,
        }
    }

    /// How far down the eye looks out of it: from the end windows, down
    /// the way over the ground ahead or astern, which the boat rides a
    /// little higher over ([`LIFT`]).
    fn tilt(self) -> f32 {
        match self {
            Window::Port => 0.0,
            _ => -DOWN,
        }
    }

    /// How wide it sees: the end windows a little wider than the port one.
    fn view(self) -> f32 {
        match self {
            Window::Port => VIEW,
            _ => END_VIEW,
        }
    }

    /// The eye at the glass, as (along, across to port, up) from the hull's
    /// middle: the port window's is on the hull's side, where it always was.
    pub fn glass(self) -> [f32; 3] {
        match self {
            Window::Port => [0.0, super::RADIUS, 0.0],
            Window::Bow => [salon::FORE + 0.02, salon::WINDOW_ACROSS, 0.0],
            Window::Stern => [salon::AFT - 0.02, salon::WINDOW_ACROSS, 0.0],
        }
    }

    /// Where the eye stands in the salon to see the window whole, a few
    /// paces back from it.
    fn stand(self) -> [f32; 3] {
        match self {
            Window::Port => [0.0, -0.065, 0.012],
            Window::Bow => [0.15, -0.005, 0.012],
            Window::Stern => [-0.15, -0.005, 0.012],
        }
    }
}

/// How far to port of the boat's way the end windows look.
const QUARTER: f32 = 0.30;
/// How far down they look.
const DOWN: f32 = 0.11;
/// How wide they see, as `VIEW`.
const END_VIEW: f32 = 0.50;
/// How much higher over the ground the boat rides, as a share of its cruise
/// height, while the eye looks out of an end window.
pub const LIFT: f32 = 0.5;

/// When in the crossing the first window's shutters close, and the
/// second's open: after the eye has turned from the glass and before it
/// turns to the next.
const SHUT: [f32; 4] = [0.22, 0.38, 0.62, 0.78];

/// How long the crossing takes, in units of the voyage: about forty seconds
/// at cruising speed, centred on the middle of the border between two seas.
pub const TRANSIT: f64 = 2.3;
/// How wide the eye sees in the salon, as `VIEW` is at the glass: a person's
/// look round a room rather than the window's narrow cone.
pub const WIDE: f32 = 0.72;
/// How often a border is one where the window may change, and how often
/// each window is chosen there; a choice of the window already looked out
/// of changes nothing.
const CHANGE: f32 = 0.5;
const PORT_SHARE: f32 = 0.4;
const BOW_SHARE: f32 = 0.3;
/// How far back a visit's choices are traced before the port window is
/// taken as given: with half the borders a choice, never in practice.
const MEMORY: i64 = 64;

fn salt(seed: f32) -> i32 {
    (seed * 9973.0) as i32
}

/// The window chosen at border `b`, the one into leg `b`, if one is.
fn chosen(seed: f32, b: i64) -> Option<Window> {
    if b <= 0 {
        return Some(Window::Port);
    }
    let (b, s) = (b as i32, salt(seed));
    if hash(b, s, 1900) >= CHANGE {
        return None;
    }
    let h = hash(b, s, 1901);
    Some(if h < PORT_SHARE {
        Window::Port
    } else if h < PORT_SHARE + BOW_SHARE {
        Window::Bow
    } else {
        Window::Stern
    })
}

/// The window leg `leg` is seen from.
pub fn window(seed: f32, leg: i64) -> Window {
    if let Some((even, odd)) = forced() {
        return if leg.rem_euclid(2) == 0 { even } else { odd };
    }
    (0..MEMORY)
        .map(|back| leg - back)
        .find_map(|b| chosen(seed, b))
        .unwrap_or(Window::Port)
}

/// For the previews only: `DIVE3D_WINDOWS` names the window every leg is
/// seen from (`port`, `bow` or `stern`), or two (`port>bow`) for the even
/// and odd legs, so that every border is a crossing from one to the other.
/// A test may set its own thread's (tests of what the port window sees at
/// given moments, made before there were other windows, set it to port).
fn forced() -> Option<(Window, Window)> {
    #[cfg(test)]
    {
        FORCED.get()
    }
    #[cfg(not(test))]
    {
        None
    }
}

#[cfg(test)]
thread_local! {
    pub static FORCED: std::cell::Cell<Option<(Window, Window)>> =
        std::cell::Cell::new(from_env());
}

#[cfg(test)]
fn from_env() -> Option<(Window, Window)> {
    let v = std::env::var("DIVE3D_WINDOWS").ok()?;
    let name = |n: &str| match n.trim() {
        "port" => Some(Window::Port),
        "bow" => Some(Window::Bow),
        "stern" => Some(Window::Stern),
        _ => None,
    };
    match v.split_once('>') {
        Some((a, b)) => Some((name(a)?, name(b)?)),
        None => name(&v).map(|w| (w, w)),
    }
}

/// Where the eye is on its way between the windows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub from: Window,
    pub to: Window,
    /// How far across: 0 at the first window's glass, 1 at the second's.
    pub s: f32,
}

impl Look {
    /// At `w`'s glass.
    pub fn at(w: Window) -> Self {
        Look {
            from: w,
            to: w,
            s: 1.0,
        }
    }

    pub fn settled(&self) -> bool {
        self.from == self.to || self.s >= 1.0
    }

    /// The window whose way the sea is kept clear for: the first until
    /// the shutters are all shut, the second from then on.
    pub fn keeping(&self) -> Window {
        if self.s >= 0.5 * (SHUT[1] + SHUT[2]) {
            self.to
        } else {
            self.from
        }
    }

    /// How far shut `w`'s shutters are: none at the glass; the first
    /// window's closing as the eye walks away from it, the second's opening
    /// as it comes up to it, and the third's shut throughout.
    pub fn shut(&self, w: Window) -> f32 {
        if self.settled() {
            0.0
        } else if w == self.from {
            super::smooth(SHUT[0], SHUT[1], self.s)
        } else if w == self.to {
            1.0 - super::smooth(SHUT[2], SHUT[3], self.s)
        } else {
            1.0
        }
    }

    /// Whether all three are shut, and nothing of the sea shows: as
    /// [`super::Pose::blind`] reads them.
    pub fn blind(&self) -> bool {
        !self.settled() && (SHUT[1]..=SHUT[2]).contains(&self.s)
    }
}

/// How far before leg `b` begins, in legs, the border into it is centred:
/// the middle of the blend into it (`voyage::Biome::graded`).
const BORDER: f64 = 0.05;

/// How far along the voyage the eye is `s` of the way across border `b`'s
/// crossing (`look`'s inverse).
pub fn crossing(b: i64, s: f64) -> f64 {
    (b as f64 - BORDER) * LEG + (s - 0.5) * TRANSIT
}

/// The first border in the first `legs` at which the window changes.
pub fn first_change(seed: f32, legs: i64) -> Option<i64> {
    (1..legs).find(|&b| window(seed, b - 1) != window(seed, b))
}

/// Which window the eye is at `x` along the voyage, or how far it is on its
/// way from one to the next.
pub fn look(seed: f32, x: f64) -> Look {
    let u = x / LEG + BORDER;
    let b = u.round() as i64;
    let s = ((x - crossing(b, 0.5)) / TRANSIT + 0.5) as f32;
    if (0.0..1.0).contains(&s) {
        let (from, to) = (window(seed, b - 1), window(seed, b));
        if from != to {
            return Look { from, to, s };
        }
    }
    Look::at(window(seed, u.floor() as i64))
}

/// The look `lead` seconds on at cruising pace from `look` at `x` along
/// the voyage, and how many seconds on that is. Settled at a window, the
/// voyage says whether a crossing will have begun; under way, the crossing
/// goes on at its own pace, and with the shutters all shut it is as they
/// open, which is when the sea is next seen.
pub fn ahead(look: &Look, seed: f32, x: f64, lead: f64) -> (Look, f64) {
    if look.settled() {
        return (self::look(seed, x + crate::voyage::SPEED * lead), lead);
    }
    // How far across a second takes the eye.
    let pace = crate::voyage::SPEED / TRANSIT;
    let step = if look.blind() {
        f64::from(SHUT[2]) + 0.01 - f64::from(look.s)
    } else {
        lead * pace
    };
    (follow(*look, Look::at(look.to), step as f32), step / pace)
}

/// The look a frame on from `was`, making for `wanted` (where the voyage
/// would put it), going no further across the salon than `most`. A swipe's
/// passage runs the voyage many times faster than cruising, and would whirl
/// the eye across the room in a moment: it crosses at its own pace and
/// catches up, and a crossing begun is finished before the next.
pub fn follow(was: Look, wanted: Look, most: f32) -> Look {
    let settle = Look::at;
    if was.settled() {
        let here = was.to;
        if wanted.to == here {
            return settle(here);
        }
        let begun = if wanted.from == here && !wanted.settled() {
            wanted.s
        } else {
            0.0
        };
        return Look {
            from: here,
            to: wanted.to,
            s: begun.min(most),
        };
    }
    let same = !wanted.settled() && wanted.from == was.from && wanted.to == was.to;
    let aim = if same {
        wanted.s
    } else if wanted.settled() && wanted.to == was.from {
        0.0
    } else {
        1.0
    };
    let s = was.s + (aim - was.s).clamp(-most, most);
    if s <= 0.0 {
        settle(was.from)
    } else if s >= 1.0 {
        settle(was.to)
    } else {
        Look { s, ..was }
    }
}

/// The eye, in the hull's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    /// (along, across to port, up) from the hull's middle.
    pub at: [f32; 3],
    /// How far round from port it looks, toward the bow.
    pub turn: f32,
    /// How far up it looks (negative is down).
    pub tilt: f32,
    /// The half-width of its view, as `world::VIEW`.
    pub view: f32,
    /// Whether it is off the glass, in the salon, which is then drawn.
    pub indoors: bool,
}

fn ease(t: f32) -> f32 {
    super::smooth(0.0, 1.0, t)
}

/// The eye for `look`: at the glass of its window, or on its way. It draws
/// back from the glass over the first fifth of the way, widening its view;
/// crosses the room and turns over the next three fifths, bowing a little
/// toward the starboard side and looking down a little at the room as it
/// goes; and goes up to the other window over the last fifth.
pub fn eye(look: &Look) -> Eye {
    if look.settled() {
        return Eye {
            at: look.to.glass(),
            turn: look.to.turn(),
            tilt: look.to.tilt(),
            view: look.to.view(),
            indoors: false,
        };
    }
    let s = look.s;
    let back = ease(s / 0.2);
    let walk = ease((s - 0.2) / 0.6);
    let up = ease((s - 0.8) / 0.2);
    let (from, to) = (look.from, look.to);
    let at = if s < 0.2 {
        super::super::mix3(from.glass(), from.stand(), back)
    } else if s < 0.8 {
        // Bowing away from the wall it turns to look at: to port when it
        // looks across at the organ and the books, to starboard otherwise,
        // so it sees the room and not a hand's breadth of panelling.
        let across = if from.turn() * to.turn() < 0.0 {
            0.04
        } else {
            -0.035
        };
        let mut at = super::super::mix3(from.stand(), to.stand(), walk);
        at[1] += across * (PI * walk).sin();
        at
    } else {
        super::super::mix3(to.stand(), to.glass(), up)
    };
    // From one end window to the other the eye turns the long way round,
    // past the starboard wall, the organ and the books, rather than back
    // out of the port window.
    let mut sweep = to.turn() - from.turn();
    if from != Window::Port && to != Window::Port {
        sweep -= TAU * sweep.signum();
    }
    Eye {
        at,
        turn: from.turn() + sweep * walk,
        tilt: from.tilt() + (to.tilt() - from.tilt()) * walk - 0.10 * (PI * walk).sin(),
        view: from.view() + (WIDE - from.view()) * back - (WIDE - to.view()) * up,
        indoors: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sea is hidden only with every shutter shut, at the glass none
    /// is, and what the sea keeps clear for changes only while it is hidden.
    #[test]
    fn the_shutters_hide_the_change() {
        for from in Window::ALL {
            for to in Window::ALL {
                if from == to {
                    continue;
                }
                let mut kept = from;
                for k in 0..=1000 {
                    let look = Look {
                        from,
                        to,
                        s: k as f32 / 1000.0,
                    };
                    // `Pose::blind` reads the shutters themselves.
                    let shut = Window::ALL.map(|w| look.shut(w)) == [1.0; 3];
                    assert_eq!(look.blind(), shut, "{look:?}");
                    if look.keeping() != kept {
                        assert!(look.blind(), "{from:?} to {to:?} changes at {}", look.s);
                        kept = look.keeping();
                    }
                    let at = eye(&look).at;
                    if at == from.glass() || at == to.glass() {
                        assert!(look.shut(from) == 0.0 || look.shut(to) == 0.0);
                    }
                }
                assert_eq!(kept, to);
            }
        }
    }

    /// Between the end windows the eye turns past the starboard wall, and
    /// ends square on the other window.
    #[test]
    fn end_to_end_turns_the_long_way() {
        for (from, to) in [(Window::Bow, Window::Stern), (Window::Stern, Window::Bow)] {
            let mid = eye(&Look { from, to, s: 0.5 }).turn;
            assert!(mid.cos() < -0.9, "{from:?} to {to:?} looks at {mid}");
            let end = eye(&Look { from, to, s: 0.8 }).turn;
            let off = (end - to.turn()).rem_euclid(TAU);
            assert!(
                off.min(TAU - off) < 1e-4,
                "{from:?} to {to:?} ends at {end}"
            );
        }
    }

    /// The window changes at some borders and not others, every window is
    /// used, and the eye is continuous across a crossing's two ends.
    #[test]
    fn windows_change_now_and_then() {
        let seed = 0.37;
        let legs: Vec<Window> = (0..72).map(|n| window(seed, n)).collect();
        let changes = legs.windows(2).filter(|p| p[0] != p[1]).count();
        assert!((10..40).contains(&changes), "{changes} changes in 72 legs");
        for w in Window::ALL {
            assert!(legs.contains(&w), "{w:?} never used");
        }
        for b in 1..72_i64 {
            if legs[b as usize - 1] == legs[b as usize] {
                continue;
            }
            let centre = crossing(b, 0.5);
            for (dx, w) in [(-0.5, legs[b as usize - 1]), (0.5, legs[b as usize])] {
                let edge = look(seed, centre + dx * TRANSIT + dx.signum() * 1e-3);
                assert_eq!(eye(&edge).at, w.glass());
                let near = look(seed, centre + dx * TRANSIT * 0.999);
                let e = eye(&near);
                let d = (0..3)
                    .map(|i| (e.at[i] - w.glass()[i]).abs())
                    .fold(0.0, f32::max);
                assert!(d < 1e-3 && (e.view - w.view()).abs() < 1e-3, "{near:?}");
            }
        }
    }

    /// A swipe past a border does not whirl the eye across the room: it
    /// crosses at its own pace, and reaches the window the voyage is at.
    #[test]
    fn the_eye_crosses_at_its_own_pace() {
        let seed = 0.37;
        let b = first_change(seed, 72).unwrap();
        let centre = crossing(b, 0.5);
        let (from, to) = (window(seed, b - 1), window(seed, b));
        // At cruising pace it keeps step with the voyage.
        let dt = 1.0 / 60.0;
        let most = 1.5 * dt * crate::voyage::SPEED as f32 / TRANSIT as f32;
        let mut l = look(seed, centre - TRANSIT);
        let mut x = centre - TRANSIT;
        while x < centre + TRANSIT {
            x += dt as f64 * crate::voyage::SPEED;
            let wanted = look(seed, x);
            l = follow(l, wanted, most);
            assert!(
                (l.s - wanted.s).abs() < 1e-3 || l.settled(),
                "{l:?} {wanted:?}"
            );
        }
        assert_eq!(l, look(seed, x));
        // A swipe from before the border to well past it: the crossing
        // still takes about as long as at cruising pace.
        let mut l = look(seed, centre - TRANSIT);
        let mut frames = 0;
        while !(l.settled() && l.to == to) {
            l = follow(l, look(seed, centre + 3.0 * TRANSIT), most);
            assert_eq!(
                (l.from, l.to),
                if l.settled() { (to, to) } else { (from, to) }
            );
            frames += 1;
        }
        let seconds = frames as f32 * dt;
        let cruise = (TRANSIT / crate::voyage::SPEED) as f32;
        assert!(
            seconds > 0.6 * cruise && seconds < 0.7 * cruise,
            "{seconds} s"
        );
    }

    /// On its way the eye stays inside the salon, clear of its walls.
    #[test]
    fn the_eye_keeps_inside_the_salon() {
        for from in Window::ALL {
            for to in Window::ALL {
                if from == to {
                    continue;
                }
                for k in 1..100 {
                    let s = k as f32 / 100.0;
                    let e = eye(&Look { from, to, s });
                    let [a, c, y] = e.at;
                    let inside = a > salon::AFT + 0.03
                        && a < salon::FORE - 0.03
                        && c > salon::STARBOARD + 0.03
                        && c < salon::PORT - 0.03
                        && y > salon::FLOOR + 0.05
                        && y < salon::CEILING - 0.05;
                    let at_glass = (0.2..0.8).contains(&s);
                    assert!(inside || !at_glass, "{from:?} to {to:?} at {s}: {:?}", e.at);
                }
            }
        }
    }
}
