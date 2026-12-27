//! The benchmark's way through the solar tour (`visuals::diagnose`). Every
//! step is a fixed tour drawn at a fixed moment, so two runs draw the same
//! frames whatever the scene was flying before: the stretches of one tour
//! that docks at a starbase (the first seed that has one), every stage of
//! its visit (the long ones at three moments), every encounter between the
//! stars, and a high orbit over every kind of world, from as few systems as
//! cover them all (each new system is maps to paint before it can be
//! timed).

use super::system::{Kind, System};
#[cfg(test)]
use super::tour::BaseStage;
use super::tour::{Phase, Tour};
use super::voyage::{self, Event};
use super::{Solar, system_for, tour};

/// The tour seed the encounters are flown in.
const ENCOUNTERS: u64 = 11;
/// How far the searches for a starbase and for the kinds of world look.
const SEARCH: u64 = 4000;
/// A stage longer than this, in seconds, is timed at three moments.
const LONG_STAGE: f64 = 40.0;

/// Where a step's tour comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Source {
    /// The tour the scene was flying when the run began (only to go back to).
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

/// A run in progress: its steps, the tour put aside while others are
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

/// The kinds of world a tour orbits, with when it is halfway through each
/// high orbit.
fn orbits(tour: &Tour) -> Vec<(Kind, f64)> {
    tour.itinerary
        .iter()
        .filter_map(|stop| {
            let planet = &tour.system.planets[stop.planet];
            let kind = match stop.moon {
                Some(m) => planet.moons.get(m)?.kind,
                None => planet.kind,
            };
            let s = tour
                .segments
                .iter()
                .find(|s| s.phase == Phase::High(*stop))?;
            Some((kind, s.start + s.duration * 0.5))
        })
        .collect()
}

/// Tour seeds that between them orbit every kind of world any tour does,
/// greedily, the fewest first found: each with the kinds it is for.
fn world_cover() -> Vec<(u64, Vec<(Kind, f64)>)> {
    let tours: Vec<(u64, Vec<(Kind, f64)>)> = (0..SEARCH)
        .map(|seed| (seed, orbits(&seeded(seed))))
        .collect();
    let mut wanted: Vec<Kind> = Kind::ALL
        .iter()
        .copied()
        .filter(|k| {
            tours
                .iter()
                .any(|(_, o)| o.iter().any(|(kind, _)| kind == k))
        })
        .collect();
    let mut cover = Vec::new();
    while !wanted.is_empty() {
        let Some((seed, orbits)) = tours
            .iter()
            .max_by_key(|(seed, o)| {
                let new = wanted
                    .iter()
                    .filter(|k| o.iter().any(|(kind, _)| kind == *k))
                    .count();
                (new, std::cmp::Reverse(*seed))
            })
            .cloned()
        else {
            break;
        };
        let mut taken = Vec::new();
        for (kind, t) in orbits {
            if let Some(i) = wanted.iter().position(|k| *k == kind) {
                wanted.remove(i);
                taken.push((kind, t));
            }
        }
        if taken.is_empty() {
            break;
        }
        cover.push((seed, taken));
    }
    cover
}

/// The steps, in an order that loads each system once.
fn plan() -> Vec<Step> {
    let mut steps = Vec::new();
    if let Some(seed) = (0..SEARCH).find(|&seed| seeded(seed).base.is_some()) {
        let tour = seeded(seed);
        let star = tour.system.star.name.clone();
        for s in &tour.segments {
            let at: &[f64] = match s.phase {
                Phase::Base(..) if s.duration > LONG_STAGE => &[0.15, 0.5, 0.85],
                _ => &[0.5],
            };
            let name = match s.phase {
                Phase::Base(_, stage) => format!("starbase {stage:?}"),
                phase => format!("{phase:?}"),
            };
            for &u in at {
                let when = if at.len() > 1 {
                    format!(" {:.0}%", u * 100.0)
                } else {
                    String::new()
                };
                steps.push(Step {
                    label: format!("tour {star} · {name}{when}"),
                    source: Source::Seed(seed),
                    t: s.start + s.duration * u,
                });
            }
        }
    }
    for event in Event::ALL {
        let tour = tour_through(ENCOUNTERS, event);
        if let Some(s) = tour.segments.iter().find(|s| s.phase == Phase::Stopover(0)) {
            for (when, u) in [("arriving", 0.2), ("middle", 0.6)] {
                steps.push(Step {
                    label: format!("encounter {} · {when}", event.slug()),
                    source: Source::Event(event),
                    t: s.start + s.duration * u,
                });
            }
        }
    }
    for (seed, orbits) in world_cover() {
        for (kind, t) in orbits {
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
    /// Step `k` of a benchmark: its tour loaded, drawn at its moment from
    /// now on; its label and that moment. None past the last.
    pub(super) fn diagnose(&mut self, k: usize) -> Option<(String, f64)> {
        if k == 0 || self.diagnosis.is_none() {
            let begun = std::time::Instant::now();
            let steps = plan();
            tracing::info!(
                steps = steps.len(),
                ms = begun.elapsed().as_millis() as u64,
                "benchmark plan for the solar tour"
            );
            if let Some(d) = self.diagnosis.take()
                && let Some(kept) = d.kept
            {
                self.tour = kept;
            }
            self.diagnosis = Some(Diagnosis {
                steps,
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
                Source::Event(event) => tour_through(ENCOUNTERS, event),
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

    /// Whether meshes, maps or a starfield are still being made for what
    /// is in view.
    pub(super) fn loading(&self) -> bool {
        self.model_library.is_some()
            || self.streamer.busy()
            || self.starfield_slot(self.tour.system.seed).is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_is_fixed_and_takes_in_everything() {
        let begun = std::time::Instant::now();
        let steps = plan();
        let took = begun.elapsed();
        let again = plan();
        assert_eq!(steps.len(), again.len());
        assert!(
            steps
                .iter()
                .zip(&again)
                .all(|(a, b)| a.label == b.label && a.t == b.t && a.source == b.source)
        );
        for event in Event::ALL {
            assert_eq!(
                steps
                    .iter()
                    .filter(|s| s.source == Source::Event(event))
                    .count(),
                2,
                "{event:?}"
            );
        }
        for stage in BaseStage::ALL {
            let name = format!("starbase {stage:?}");
            assert!(steps.iter().any(|s| s.label.contains(&name)), "{stage:?}");
        }
        let worlds: Vec<&str> = steps
            .iter()
            .filter(|s| s.label.starts_with("world"))
            .map(|s| s.label.as_str())
            .collect();
        // Every kind any tour orbits; moons only ever seen from their
        // planet's orbit are in those steps' frames.
        let orbited: std::collections::HashSet<Kind> = (0..SEARCH)
            .flat_map(|seed| orbits(&seeded(seed)))
            .map(|(kind, _)| kind)
            .collect();
        for kind in orbited.iter() {
            assert!(
                worlds.iter().any(|w| w.contains(kind.name())),
                "{kind:?} in {worlds:?}"
            );
        }
        assert!(orbited.len() >= 10);
        let systems: std::collections::HashSet<String> =
            steps.iter().map(|s| format!("{:?}", s.source)).collect();
        println!(
            "{} steps over {} tours, {} kinds of world, planned in {took:?}",
            steps.len(),
            systems.len(),
            worlds.len()
        );
        for s in &steps {
            println!("  {:?} {} t={:.1}", s.source, s.label, s.t);
        }
    }
}
