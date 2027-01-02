//! A swipe on the porthole: the voyage's time run on to the next stop, or
//! back through the last one, fast, and slowing as it gets there.

use super::{HOLD, TURN};

/// How fast time runs at most, in the voyage's seconds a second, and how much
/// faster for each stop more it has to go, up to `RUSH_MOST`.
const RUSH: f64 = 50.0;
const RUSH_MOST: f64 = 120.0;
/// How it slows towards where it is bound: this much slower a second nearer.
const SLOWING: f64 = 2.0;
/// How quickly it picks up speed, a second.
const GAINING: f64 = 120.0;
/// Where in a stop it ends: the stop's own weather just settled.
const LANDING: f64 = TURN as f64 + 1.0;
/// The longest a frame counts for: after a longer one it does not leap.
const LONGEST: f64 = 0.05;

/// How the voyage's time runs.
pub struct Passage {
    /// The stop it is bound for, and whether a swipe back set it off.
    bound: Option<(i64, bool)>,
    /// How fast it runs, back if negative; 1 when none is under way.
    speed: f64,
    /// The app's clock at the last frame.
    last: f64,
}

impl Passage {
    pub fn none() -> Self {
        Self {
            bound: None,
            speed: 1.0,
            last: 0.0,
        }
    }

    /// Set off `legs` stops on (or back) from `clock`, or from where it is
    /// bound already.
    pub fn travel(&mut self, legs: i32, clock: f64) {
        let from = self.bound.map_or(stop_of(clock), |(to, _)| to);
        self.bound = Some((from + i64::from(legs), legs < 0));
    }

    /// Whether time runs otherwise than usual.
    pub fn under_way(&self) -> bool {
        self.bound.is_some() || self.speed != 1.0
    }

    /// Whether it runs too fast for what flashes, or backwards.
    pub fn rushing(&self) -> bool {
        self.speed > 2.0 || self.back()
    }

    /// Which way it is bound: 1 on, or -1 back.
    pub fn way(&self) -> i64 {
        match self.bound {
            Some((_, true)) => -1,
            Some(_) => 1,
            None if self.back() => -1,
            None => 1,
        }
    }

    pub fn back(&self) -> bool {
        self.speed < 0.0
    }

    /// At `seconds` of the app's clock, the voyage's reading `clock`: how much
    /// further on that is than it reads. `may` is how fast it may run, for the
    /// sky of where it runs to to be drawn in time.
    pub fn advance(&mut self, seconds: f64, clock: f64, may: f64) -> f64 {
        let dt = (seconds - self.last).clamp(0.0, LONGEST);
        self.last = seconds;
        if !self.under_way() {
            return 0.0;
        }
        // How far to where it ends, and which way.
        let (way, left, stops) = match self.bound {
            Some((to, back)) => {
                let off = to as f64 * HOLD + LANDING - clock;
                let stops = (to - stop_of(clock)).abs().max(1);
                if back && off < 0.0 {
                    (-1.0, -off, stops)
                } else if !back && off > 0.0 {
                    (1.0, off, stops)
                } else {
                    self.bound = None;
                    (1.0, 0.0, 1)
                }
            }
            None => (1.0, 0.0, 1),
        };
        let most = (RUSH * (1.0 + 0.5 * (stops - 1) as f64)).min(RUSH_MOST);
        let speed = (1.0 + SLOWING * left).min(most).min(may);
        let wanted = way * speed;
        // It loses speed as quickly as it has to.
        let slower = wanted * self.speed > 0.0 && wanted.abs() < self.speed.abs();
        let step = if slower { 8.0 } else { 1.0 } * GAINING * dt;
        self.speed += (wanted - self.speed).clamp(-step, step);
        (self.speed - 1.0) * dt
    }
}

fn stop_of(clock: f64) -> i64 {
    (clock / HOLD).floor() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the swipes `swipes` (at a frame, so many stops) from `clock`, time
    /// never running faster than `may`: where it runs as usual again, and after
    /// how many frames.
    fn run(clock: f64, swipes: &[(usize, i32)], may: f64) -> (f64, usize) {
        let mut passage = Passage::none();
        let mut clock = clock;
        for frame in 0..6000 {
            for &(_, legs) in swipes.iter().filter(|(at, _)| *at == frame) {
                passage.travel(legs, clock);
            }
            if frame > swipes[swipes.len() - 1].0 && !passage.under_way() {
                return (clock, frame);
            }
            clock += 1.0 / 60.0;
            let on = passage.advance(frame as f64 / 60.0, clock, may);
            // (Before it has slowed down as much as it may.)
            assert!(frame < 30 || on < (may + 1.0) / 60.0);
            clock += on;
        }
        panic!("it never arrived");
    }

    const ANY: f64 = f64::INFINITY;

    #[test]
    fn it_runs_no_faster_than_it_may() {
        let (clock, frames) = run(740.0, &[(0, 1)], 10.0);
        assert!((813.0..814.0).contains(&clock), "{clock}");
        assert!(frames > 60 * 7, "{frames} frames");
    }

    #[test]
    fn a_swipe_goes_to_the_next_stop_or_the_last() {
        for into in [0.0, 5.0, 40.0, 99.0] {
            let (clock, frames) = run(700.0 + into, &[(0, 1)], ANY);
            assert!((813.0..814.0).contains(&clock), "on from {into}: {clock}");
            assert!(frames < 60 * 6, "on from {into}: {frames} frames");
            let (clock, frames) = run(700.0 + into, &[(0, -1)], ANY);
            assert!((612.0..614.0).contains(&clock), "back from {into}: {clock}");
            assert!(frames < 60 * 11, "back from {into}: {frames} frames");
        }
    }

    #[test]
    fn swipes_add_up() {
        let (clock, _) = run(740.0, &[(0, 1), (20, 1), (30, 1)], ANY);
        assert!((1013.0..1014.0).contains(&clock), "{clock}");
        let (clock, _) = run(740.0, &[(0, -1), (20, -1)], ANY);
        assert!((512.0..514.0).contains(&clock), "{clock}");
        // On, and thought better of: back to the start of the same stop.
        let (clock, _) = run(740.0, &[(0, 1), (30, -1)], ANY);
        assert!((712.0..714.0).contains(&clock), "{clock}");
        // Back, and thought better of: on from there.
        let (clock, _) = run(740.0, &[(0, -1), (20, 1)], ANY);
        assert!((712.0..740.0).contains(&clock), "{clock}");
    }
}
