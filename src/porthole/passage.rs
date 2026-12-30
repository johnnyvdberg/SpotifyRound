//! A swipe on the porthole: the voyage's time run on to the next stop, or
//! back through the last one, fast, and slowly where the mist hides the
//! change between two.

use super::{HOLD, MIST_OUT};

/// How fast time runs at most, in the voyage's seconds a second, and how much
/// faster for each stop more it has to go, up to `RUSH_MOST`.
const RUSH: f64 = 50.0;
const RUSH_MOST: f64 = 120.0;
/// How it slows towards a change of stop: this much slower a second nearer.
const SLOWING: f64 = 2.0;
/// How quickly it picks up speed, a second.
const GAINING: f64 = 120.0;
/// Where in a stop going back ends: the mist just gone and the stars out.
const LANDING: f64 = MIST_OUT as f64 + 3.0;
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

    pub fn back(&self) -> bool {
        self.speed < 0.0
    }

    /// At `seconds` of the app's clock, the voyage's reading `clock`: how much
    /// further on that is than it reads. `drawn` is whether the sky of the
    /// stop it is in is, which the mist hides until then.
    pub fn advance(&mut self, seconds: f64, clock: f64, drawn: bool) -> f64 {
        let dt = (seconds - self.last).clamp(0.0, LONGEST);
        self.last = seconds;
        if !self.under_way() {
            return 0.0;
        }
        let stop = stop_of(clock);
        let begins = stop as f64 * HOLD;
        // How far to where it slows down, and which way.
        let (way, left, stops) = match self.bound {
            Some((to, _)) if to > stop => (1.0, begins + HOLD - clock, to - stop),
            Some((to, _)) if to < stop => (-1.0, clock - begins, stop - to),
            Some((_, true)) if clock > begins + LANDING => (-1.0, clock - begins - LANDING, 1),
            _ => {
                self.bound = None;
                (1.0, 0.0, 1)
            }
        };
        let most = (RUSH * (1.0 + 0.5 * (stops - 1) as f64)).min(RUSH_MOST);
        let speed = if drawn {
            (1.0 + SLOWING * left).min(most)
        } else {
            1.0
        };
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

    /// Runs the swipes `swipes` (at a frame, so many stops) from `clock`, each
    /// new stop's sky taking 16 frames to draw: where time runs as usual
    /// again, after how many frames, and the most it had moved in a frame
    /// while a sky was not drawn.
    fn run(clock: f64, swipes: &[(usize, i32)]) -> (f64, usize, f64) {
        let mut passage = Passage::none();
        let (mut clock, mut most) = (clock, 0.0f64);
        let (mut stop, mut since) = (stop_of(clock), 16);
        for frame in 0..6000 {
            for &(_, legs) in swipes.iter().filter(|(at, _)| *at == frame) {
                passage.travel(legs, clock);
            }
            if frame > swipes[swipes.len() - 1].0 && !passage.under_way() {
                return (clock, frame, most);
            }
            let before = clock;
            clock += 1.0 / 60.0;
            clock += passage.advance(frame as f64 / 60.0, clock, since >= 16);
            since += 1;
            if stop_of(clock) != stop {
                (stop, since) = (stop_of(clock), 0);
            }
            if since > 0 && since < 16 {
                most = most.max((clock - before).abs());
            }
        }
        panic!("it never arrived");
    }

    #[test]
    fn a_swipe_goes_to_the_next_stop_or_the_last() {
        for into in [0.0, 5.0, 40.0, 99.0] {
            let (clock, frames, most) = run(700.0 + into, &[(0, 1)]);
            assert!((800.0..800.4).contains(&clock), "on from {into}: {clock}");
            assert!(frames < 60 * 6, "on from {into}: {frames} frames");
            // 16 of these are over while the mist hides all of the glass.
            assert!(most < 0.025, "on from {into}: {most} s a frame");
            let (clock, frames, most) = run(700.0 + into, &[(0, -1)]);
            assert!((607.0..609.0).contains(&clock), "back from {into}: {clock}");
            assert!(frames < 60 * 11, "back from {into}: {frames} frames");
            assert!(most < 0.025, "back from {into}: {most} s a frame");
        }
    }

    #[test]
    fn swipes_add_up() {
        let (clock, ..) = run(740.0, &[(0, 1), (20, 1), (30, 1)]);
        assert!((1000.0..1000.4).contains(&clock), "{clock}");
        let (clock, ..) = run(740.0, &[(0, -1), (20, -1)]);
        assert!((507.0..509.0).contains(&clock), "{clock}");
        // On, and thought better of: back to the start of the same stop.
        let (clock, ..) = run(740.0, &[(0, 1), (30, -1)]);
        assert!((707.0..709.0).contains(&clock), "{clock}");
        // Back, and thought better of: on from there.
        let (clock, ..) = run(740.0, &[(0, -1), (20, 1)]);
        assert!((708.0..740.0).contains(&clock), "{clock}");
    }
}
