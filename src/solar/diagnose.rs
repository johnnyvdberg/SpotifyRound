//! The diagnostic run's way through the solar tour (`visuals::diagnose`):
//! every stretch of the tour flying now, every encounter between the
//! stars, a starbase visit from approach to climb, and an orbit of each
//! kind of world, each found in a tour of its own and drawn at a fixed
//! moment in it.

use super::system::{Kind, System};
use super::tour::{BaseStage, Phase, Tour};
use super::voyage::{self, Event};
use super::{Solar, system_for, tour};

/// Where a step's tour comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Source {
    /// The tour the scene was flying when the run began.
    Current,
    /// A tour whose jump stops for this encounter alone.
    Event(Event),
    /// The tour seeded so.
    Seed(u64),
}

struct Step {
    label: String,
    source: Source,
    t: f64,
}

/// A run in progress: its steps, the tour put aside while another is
/// flown, and which tour is loaded.
pub(super) struct Diagnosis {
    steps: Vec<Step>,
    kept: Option<Tour>,
    loaded: Source,
}

/// Visit 0 of the tour seeded `base`, its jump stopping for `event` alone.
fn tour_through(base: u64, event: Event) -> Tour {
    let system = system_for(base, 0);
    let next = system_for(base, 1);
    let drive = tour::drive_to(&next).0;
    let mut rng = super::system::Rng::new(base ^ 0x5eed);
    let stops = vec![voyage::Stopover { event, variant: 7 }];
    let passage = voyage::Passage::with_stops(stops, drive, &mut rng);
    let arrival = tour::drive_to(&system).0;
    Tour::plan(system, vec![next], false, 1, 1, passage, arrival)
}

fn seeded(seed: u64) -> Tour {
    Tour::new(System::generate(seed), System::generate(seed + 1))
}

/// The steps: the current tour's stretches at their middles; each
/// encounter early and in the thick of it; each stage of a starbase visit
/// (the way through the habitat three times); the high orbit of a world of
/// each kind.
fn plan(current: &Tour) -> Vec<Step> {
    let mut steps = Vec::new();
    let star = current.system.star.name.clone();
    for s in &current.segments {
        steps.push(Step {
            label: format!("tour {star} · {:?}", s.phase),
            source: Source::Current,
            t: s.start + s.duration * 0.5,
        });
    }
    for event in Event::ALL {
        let tour = tour_through(11, event);
        if let Some(s) = tour.segments.iter().find(|s| s.phase == Phase::Stopover(0)) {
            for (when, u) in [("early", 0.2), ("middle", 0.6)] {
                steps.push(Step {
                    label: format!("encounter {} · {when}", event.slug()),
                    source: Source::Event(event),
                    t: s.start + s.duration * u,
                });
            }
        }
    }
    if let Some((seed, tour)) = (0..600u64).find_map(|seed| {
        let tour = seeded(seed);
        tour.base.is_some().then_some((seed, tour))
    }) {
        for s in &tour.segments {
            let Phase::Base(_, stage) = s.phase else {
                continue;
            };
            let at: &[f64] = if stage == BaseStage::Tunnel { &[0.1, 0.45, 0.9] } else { &[0.5] };
            for &u in at {
                steps.push(Step {
                    label: format!("starbase · {stage:?} {:.0}%", u * 100.0),
                    source: Source::Seed(seed),
                    t: s.start + s.duration * u,
                });
            }
        }
    }
    let kinds = [
        Kind::Terran,
        Kind::Ocean,
        Kind::Jungle,
        Kind::Desert,
        Kind::Lava,
        Kind::Ice,
        Kind::Barren,
        Kind::GasGiant,
        Kind::IceGiant,
        Kind::Hazy,
        Kind::Cloudy,
    ];
    for kind in kinds {
        let found = (0..300u64).find_map(|seed| {
            let tour = seeded(seed);
            let stop = tour
                .itinerary
                .iter()
                .copied()
                .find(|s| s.moon.is_none() && tour.system.planets[s.planet].kind == kind)?;
            let s = tour.segments.iter().find(|s| s.phase == Phase::High(stop))?;
            Some((seed, s.start + s.duration * 0.5))
        });
        if let Some((seed, t)) = found {
            steps.push(Step {
                label: format!("world {} · high orbit", kind.name()),
                source: Source::Seed(seed),
                t,
            });
        }
    }
    steps
}

impl Solar {
    /// Step `k` of a diagnostic run: its tour loaded, drawn at its moment
    /// from now on; its label and that moment. None past the last.
    pub(super) fn diagnose(&mut self, k: usize) -> Option<(String, f64)> {
        if k == 0 || self.diagnosis.is_none() {
            self.diagnosis = Some(Diagnosis {
                steps: plan(&self.tour),
                kept: None,
                loaded: Source::Current,
            });
        }
        let d = self.diagnosis.as_mut()?;
        let step = d.steps.get(k)?;
        let (label, source, t) = (step.label.clone(), step.source, step.t);
        if source != d.loaded {
            let tour = match source {
                Source::Current => d.kept.take()?,
                Source::Event(event) => tour_through(11, event),
                Source::Seed(seed) => seeded(seed),
            };
            let old = std::mem::replace(&mut self.tour, tour);
            if d.loaded == Source::Current {
                d.kept = Some(old);
            }
            d.loaded = source;
        }
        self.fixed = true;
        self.hud_at = f64::NEG_INFINITY;
        Some((label, t))
    }

    /// The run over: the tour it was flying back, on the clock again.
    pub(super) fn end_diagnosis(&mut self) {
        if let Some(d) = self.diagnosis.take()
            && let Some(kept) = d.kept
        {
            self.tour = kept;
        }
        self.fixed = false;
        self.hud_at = f64::NEG_INFINITY;
    }

    /// Whether maps or a starfield are still being made for what is in view.
    pub(super) fn loading(&self) -> bool {
        self.streamer.busy() || self.starfield_slot(self.tour.system.seed).is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_takes_in_every_encounter_a_starbase_and_the_worlds() {
        let steps = plan(&seeded(3));
        for event in Event::ALL {
            assert_eq!(
                steps.iter().filter(|s| s.source == Source::Event(event)).count(),
                2,
                "{event:?}"
            );
        }
        let base = steps.iter().filter(|s| s.label.starts_with("starbase")).count();
        assert!(base >= 9, "{base} starbase steps");
        assert!(steps.iter().filter(|s| s.label.starts_with("world")).count() >= 6);
        assert!(steps.iter().any(|s| s.source == Source::Current));
    }
}
