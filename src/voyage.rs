//! Where the Nautilus is on its voyage, and how deep.
//!
//! The 3D dive draws the voyage, but it is steered from here: how far the Nautilus has come, how high it cruises above
//! the seabed and how deep it is below the surface. Keeping that state on the
//! CPU lets a swipe carry the boat on to the next stretch of sea, and lets the
//! depth follow a dive profile at a believable rate of climb, rather than jump
//! with every change of biome.
//!
//! The biome sequence mirrors `leg` in `dive3d/scene.wesl`; the two
//! must agree, or the seabed would change character where the voyage says it
//! does not.

use std::f64::consts::TAU;

/// World units the Nautilus covers per second; one unit is about eleven metres.
pub const SPEED: f64 = 0.055;
/// World units per leg of the voyage, and the share of a leg spent changing
/// into the next biome. At the survey pace of [`SPEED`] a leg is five minutes,
/// so each sea is given enough world to explore rather than being hurried
/// through; the blend is kept near thirty seconds.
pub const LEG: f64 = 16.5;
const BLEND: f64 = 0.10;
/// The share of a leg over which the seabed's depth and relief grade into the
/// next sea's, centred on the same border as [`BLEND`] but wider, so the floor
/// slopes down into a deeper sea, or up out of it, rather than stepping. It
/// stops short of the museum's doors, which stand on its own floor.
pub const GRADE: f64 = 0.24;
pub const BIOMES: usize = 18;
/// The order the legs come in, by biome: shallows, the coral garden, the
/// seagrass meadow, the kelp forest, the blue hole, the sargasso, the trench,
/// the wrecks, the vents, Atlantis, the drowned city, the brine flats, the
/// lava cave, the bloom, the glass-sponge reef, the abyss, polar ice, and
/// round again. A biome's number is its place in every
/// per-biome table, which the original eight keep and the newer seas take at
/// the end of, so adding them never moved a landmark or the reference
/// screenshots. The voyage still takes the trench between the sargasso and
/// the wrecks, where the seabed first breaks away below a still sunlit rim,
/// and the cave after Atlantis, where the massif rises; the drowned city, the
/// last sea added, follows Atlantis, so the ruins of the oldest city give way
/// to the towers of the newest. Of the three seas added last, the meadow
/// keeps to the sunlit shelf between the reef and the kelp, the blue hole
/// opens in the bank after the forest, and the glass sponges stand in the
/// cold before the abyss. The drowned museum, the last added, stands beyond
/// the drowned city, its halls the city's grandest buildings.
pub const ORDER: [usize; BIOMES] = [0, 8, 14, 1, 16, 9, 7, 2, 10, 3, 13, 17, 11, 4, 12, 15, 5, 6];

/// The visit seed as the shader and the seabed see it: `visit` folded into
/// 0..1. Seed 0 is the canonical circuit, so the reference sheet and every
/// place named for a biome keep their meaning; every other visit shuffles the
/// eighteen legs, so a new visit does not enter the biomes in the same order.
pub fn seed_of(visit: u64) -> f32 {
    (visit % 1_000_003) as f32 / 1_000_003.0
}

/// One 32-bit avalanche step.
fn mix32(mut x: u32) -> u32 {
    x = x.wrapping_add(0x9e37_79b9);
    x = (x ^ (x >> 16)).wrapping_mul(0x21f0_aaad);
    x = (x ^ (x >> 15)).wrapping_mul(0x735a_2d97);
    x ^ (x >> 15)
}

/// The order the legs come in for a visit: [`ORDER`] itself for seed 0, and a
/// deterministic Fisher-Yates shuffle of it for every other seed.
pub fn order_for(seed: f32) -> [usize; BIOMES] {
    let mut order = ORDER;
    if seed == 0.0 {
        return order;
    }
    let mut state = seed.to_bits() ^ 0x9e37_79b9;
    for i in (1..BIOMES).rev() {
        state = mix32(state);
        let j = (state as usize) % (i + 1);
        order.swap(i, j);
    }
    order
}

/// Where a visit starts within its first leg: on a settled stretch, rather than
/// mid-transition.
const START: f64 = LEG * 0.12;
/// Where a swipe lands within a leg, for the same reason.
const LANDING: f64 = LEG * 0.15;
/// Seconds a swipe takes to carry the Nautilus to the next leg. It scales with
/// the leg, so a longer voyage keeps the same speed through a swipe.
const PASSAGE: f64 = 5.15 * (LEG / 5.0);

/// Depth of the seabed below the surface in each biome, in world units:
/// shallows, forest, wrecks, Atlantis, lava cave, abyss, polar ice, trench
/// (its rim: the trench falls away beside the boat, not under it), then the
/// newer seas: coral, sargasso, vents, brine flats, bloom and the drowned
/// city, whose streets lie deep enough that its towers rise into the gloom
/// without ever breaking the surface; then the seagrass meadow, shallow as
/// the shallows, the glass sponges, deep and cold, and the blue hole's bank
/// (the hole itself is the seabed's, which the helm follows down); then the
/// museum's floor, shallow enough for daylight through its roof.
const SEABED: [f64; BIOMES] = [
    1.0, 3.2, 6.0, 9.0, 13.0, 40.0, 3.0, 4.5, 1.8, 2.8, 9.0, 6.0, 12.0, 8.0, 1.4, 11.0, 2.5, 4.0,
];
/// The band the Nautilus cruises in above the seabed, per biome.
const CRUISE: [(f64, f64); BIOMES] = [
    (0.25, 0.55),
    // Low among the trunks of the forest, as the divers walk it.
    (0.22, 0.55),
    (0.25, 1.20),
    (0.25, 1.00),
    (0.22, 0.55),
    (0.25, 2.00),
    // Under the ice the Nautilus keeps close beneath the pack.
    (1.25, 2.30),
    // Low along the trench's rim, so the window looks over its edge.
    (0.25, 0.70),
    // Coral: low over the reef, close enough to read its heads and fans.
    (0.25, 0.55),
    // The sargasso: just under the weed rafts, in their green-gold light.
    (0.55, 0.95),
    // The vents: above the chimneys, the plume drifting over the glass.
    (0.30, 0.90),
    // The brine flats: low, so the salt crust fills the lower window.
    (0.25, 0.70),
    // The bloom: among the jellyfish, in the open water over the ooze.
    (0.30, 1.40),
    // The drowned city: down its avenue at the height of the lower floors,
    // so the window looks along lit facades and up at the spires.
    (0.45, 1.30),
    // The meadow: low over the grass, among the mangroves' roots.
    (0.20, 0.50),
    // The glass sponges: low over the mounds, so their lattices stand
    // against the dark; any higher and the dim water hides the reef.
    (0.25, 0.55),
    // The blue hole: low over the bank, then down the shaft along its wall.
    (0.30, 0.80),
    // The museum: at the height of the exhibits' heads, under the galleries.
    (0.55, 0.70),
];
/// The highest the Nautilus may rise above the seabed: a fathom under the
/// surface in the shallows, under the cave's vault, and clear of the ice. The
/// coral garden keeps a little under the surface too; the other new seas are
/// open water, the drowned city's avenue among them; the meadow keeps under
/// the mangroves' arches and the blue hole's bank under the surface; and the
/// museum's halls under their roofs (`world::museum` keeps the helm under
/// each hall's own vault).
const CEILING: [f64; BIOMES] = [
    0.70, 99.0, 99.0, 99.0, 0.62, 99.0, 2.45, 99.0, 0.90, 99.0, 99.0, 99.0, 99.0, 99.0, 0.75, 99.0,
    1.5, 0.8,
];
/// Closest the Nautilus comes to the seabed.
const CLEARANCE: f64 = 0.15;
/// The lava cave, and the height of its vault above its floor. The vault is drawn wherever the cave covers a third of the
/// view's biome mix, so from there on the Nautilus must already be under it.
const CAVE: usize = 4;
const CAVE_ROOF: f64 = 0.95;
const CAVE_SHOWS: f64 = 0.3;
// The highest the Nautilus may cruise in the cave must keep it under the vault.
const _: () = assert!(CEILING[CAVE] < CAVE_ROOF - 0.1);

/// What the shader needs to know about the voyage for one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
    /// World units travelled.
    pub x: f64,
    /// Height above the seabed.
    pub altitude: f64,
    /// Depth below the surface.
    pub depth: f64,
}

/// A swipe in progress: the voyage's offset eases from `from` to `to`.
#[derive(Clone, Copy, Debug)]
struct Passage {
    begun: f64,
    from: f64,
    to: f64,
}

#[derive(Debug, Default)]
pub struct Voyage {
    seed: Option<f32>,
    last: f64,
    /// How far swipes have moved the Nautilus on from where time alone would
    /// have taken it.
    offset: f64,
    passage: Option<Passage>,
    depth: f64,
}

impl Voyage {
    /// Advance to `seconds` into the visit. A new seed, or the clock running
    /// backwards, starts a fresh voyage; a jump in time puts the Nautilus
    /// straight on its dive profile instead of easing it there.
    pub fn advance(&mut self, seconds: f64, seed: f32) -> Position {
        let fresh = self.seed != Some(seed) || seconds < self.last;
        if fresh {
            *self = Self {
                seed: Some(seed),
                last: seconds,
                ..Self::default()
            };
        }
        let dt = seconds - self.last;
        self.last = seconds;
        if let Some(passage) = self.passage
            && seconds >= passage.begun + PASSAGE
        {
            self.offset = passage.to;
            self.passage = None;
        }

        let x = self.x(seconds);
        let order = order_for(seed);
        let here = Biome::in_order(x, &order);
        let seabed = Biome::graded(x, &order).mix(SEABED);
        let low = here.mix(CRUISE.map(|band| band.0));
        let high = here.mix(CRUISE.map(|band| band.1));
        let mut ceiling = here.mix(CEILING);
        // Blending "no limit" with the cave's limit would leave the boat above
        // the vault, so the stalactites hang from nothing. Bring the cave's
        // ceiling down as the cave begins, in inverse so it falls smoothly.
        let cave = here.weight(CAVE);
        if cave > 0.0 {
            let t = (cave / CAVE_SHOWS).clamp(0.0, 1.0);
            let t = t * t * (3.0 - 2.0 * t);
            ceiling =
                ceiling.min(1.0 / (1.0 / ceiling + (1.0 / CEILING[CAVE] - 1.0 / ceiling) * t));
        }

        // A slow dive profile: long swells up and down through the cruising band.
        let phase = f64::from(seed) * 40.0;
        let swell = 0.5
            + 0.30 * (seconds * TAU / 97.0 + phase).sin()
            + 0.20 * (seconds * TAU / 41.0 + phase * 1.7).sin();
        let target = seabed - (low + (high - low) * swell.clamp(0.0, 1.0));

        // The boat answers the planes slowly, except when a swipe hurries it on.
        let lag = if self.passage.is_some() { 0.8 } else { 2.5 };
        if fresh || dt > 0.5 {
            self.depth = target;
        } else {
            self.depth += (target - self.depth) * (1.0 - (-dt / lag).exp());
        }
        // Never into the seabed, and never through the surface, the vault or the ice.
        self.depth = self
            .depth
            .clamp(seabed - ceiling, seabed - CLEARANCE)
            .max(0.05);
        Position {
            x,
            altitude: seabed - self.depth,
            depth: self.depth,
        }
    }

    /// Carry the Nautilus `legs` legs on (or back, if negative), landing on a
    /// settled stretch of that leg. Swipes made during a passage add up.
    pub fn travel(&mut self, legs: i32, seconds: f64) {
        if self.seed.is_none() {
            return;
        }
        let leg = (self.bound(seconds) / LEG).floor() + f64::from(legs);
        let landing = leg * LEG + LANDING;
        let end = seconds + PASSAGE;
        self.passage = Some(Passage {
            begun: seconds,
            from: self.offset_at(seconds),
            to: landing - base(end),
        });
    }

    /// Where the Nautilus is bound: where a swipe's passage will land it, or
    /// where it is when none is under way.
    pub fn bound(&self, seconds: f64) -> f64 {
        match self.passage {
            Some(passage) => base(passage.begun + PASSAGE) + passage.to,
            None => self.x(seconds),
        }
    }

    fn x(&self, seconds: f64) -> f64 {
        base(seconds) + self.offset_at(seconds)
    }

    fn offset_at(&self, seconds: f64) -> f64 {
        match self.passage {
            Some(passage) => {
                let t = ((seconds - passage.begun) / PASSAGE).clamp(0.0, 1.0);
                // Ease in and out, so the boat surges away and settles again.
                let eased = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
                passage.from + (passage.to - passage.from) * eased
            }
            None => self.offset,
        }
    }
}

/// The seconds into a visit, with no swipes, at which the Nautilus is
/// `share` of the way through leg `leg` (the benchmark's moments).
pub fn leg_seconds(leg: usize, share: f64) -> f64 {
    ((leg as f64 + share) * LEG - START) / SPEED
}

/// Where time alone would have taken the Nautilus.
pub(crate) fn base(seconds: f64) -> f64 {
    seconds * SPEED + START
}

/// The biomes at one point of the voyage: `a` turning into `b` by `w`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Biome {
    pub a: usize,
    pub b: usize,
    pub w: f64,
}

impl Biome {
    /// The same sequence as `leg` in `dive3d/scene.wesl`, with the order the
    /// visit's seed gives.
    pub fn at(x: f64, seed: f32) -> Self {
        Self::in_order(x, &order_for(seed))
    }

    /// As [`Biome::at`], with the eighteen-leg circuit already shuffled.
    pub fn in_order(x: f64, order: &[usize; BIOMES]) -> Self {
        let u = x / LEG;
        let k = u.floor();
        let id = |k: f64| order[(k as i64).rem_euclid(BIOMES as i64) as usize];
        let t = ((u - k - (1.0 - BLEND)) / BLEND).clamp(0.0, 1.0);
        Self {
            a: id(k),
            b: id(k + 1.0),
            w: t * t * (3.0 - 2.0 * t),
        }
    }

    /// As [`Biome::in_order`], but changing over [`GRADE`] rather than
    /// [`BLEND`]: how the seabed's depth and relief run from one sea to the
    /// next.
    pub fn graded(x: f64, order: &[usize; BIOMES]) -> Self {
        // Shifted so the middle of each border falls on a whole leg.
        let u = x / LEG + 0.5 * BLEND;
        let k = u.round();
        let id = |k: f64| order[(k as i64).rem_euclid(BIOMES as i64) as usize];
        let t = ((u - k) / GRADE + 0.5).clamp(0.0, 1.0);
        Self {
            a: id(k - 1.0),
            b: id(k),
            w: t * t * (3.0 - 2.0 * t),
        }
    }

    /// Which leg of the canonical circuit starts with biome `id`.
    #[cfg(test)]
    pub fn leg_of(id: usize) -> usize {
        ORDER.iter().position(|&b| b == id).unwrap_or(0)
    }

    /// One of the two seas, dithered by the blend with `h` (0 to 1): what
    /// is placed cell by cell takes one or the other, so the change between
    /// them is a mix rather than a seam.
    pub fn dithered(&self, h: f32) -> usize {
        if f64::from(h) < self.w {
            self.b
        } else {
            self.a
        }
    }

    /// How much of biome `id` there is here, 0 to 1.
    pub fn weight(&self, id: usize) -> f64 {
        let mut weight = 0.0;
        if self.a == id {
            weight += 1.0 - self.w;
        }
        if self.b == id {
            weight += self.w;
        }
        weight
    }

    fn mix(&self, values: [f64; BIOMES]) -> f64 {
        values[self.a] + (values[self.b] - values[self.a]) * self.w
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ATLANTIS: usize = 3;
    const ABYSS: usize = 5;

    #[test]
    fn every_leg_lasts_five_minutes() {
        assert!(
            (LEG / SPEED - 300.0).abs() < 1e-9,
            "a leg is {:.3} s",
            LEG / SPEED
        );
    }

    #[test]
    fn a_visit_starts_in_the_seeds_biome() {
        let mut voyage = Voyage::default();
        let at = voyage.advance(0.0, 0.0);
        assert_eq!(Biome::at(at.x, 0.0).a, 0);
        let order = order_for(0.5);
        let at = voyage.advance(0.0, 0.5);
        assert_eq!(Biome::at(at.x, 0.5).a, order[0]);
        assert_ne!(
            order, ORDER,
            "a visit should not repeat the canonical circuit"
        );
    }

    #[test]
    fn a_seeded_circuit_is_stable_and_covers_every_biome() {
        for visit in [0u64, 1, 7, 42, 500_000] {
            let seed = seed_of(visit);
            let order = order_for(seed);
            assert_eq!(
                order,
                order_for(seed),
                "the same visit gives the same circuit"
            );
            let mut seen = order;
            seen.sort_unstable();
            assert_eq!(seen, std::array::from_fn::<usize, BIOMES, _>(|i| i));
            // Every leg is one of the eighteen, and the legs either side of a
            // border differ.
            for leg in 0..2 * BIOMES {
                let a = Biome::in_order((leg as f64 + 0.45) * LEG, &order).a;
                let b = Biome::in_order((leg as f64 + 1.45) * LEG, &order).a;
                assert_ne!(a, b);
            }
        }
        assert_eq!(order_for(0.0), ORDER, "seed 0 is the reference circuit");
    }

    #[test]
    fn a_swipe_carries_the_nautilus_to_the_next_leg() {
        let mut voyage = Voyage::default();
        let mut seconds = 10.0;
        let before = voyage.advance(seconds, 0.0);
        voyage.travel(1, seconds);
        let mut last = before.x;
        while seconds < 10.0 + PASSAGE + 0.1 {
            seconds += 1.0 / 60.0;
            let at = voyage.advance(seconds, 0.0);
            assert!(at.x >= last, "the passage should only go forward");
            last = at.x;
        }
        assert_eq!(
            Biome::at(last, 0.0).a,
            8,
            "the next leg is the coral garden"
        );
        // And the voyage carries on at its own pace afterwards.
        let later = voyage.advance(seconds + 10.0, 0.0);
        assert!((later.x - last - 10.0 * SPEED).abs() < 1e-6);
    }

    #[test]
    fn swipes_back_and_forth_add_up() {
        let mut voyage = Voyage::default();
        voyage.advance(30.0, 0.0);
        voyage.travel(1, 30.0);
        voyage.travel(1, 30.5);
        let at = voyage.advance(30.5 + PASSAGE + 0.1, 0.0);
        assert_eq!(Biome::at(at.x, 0.0).a, 14, "two legs on is the meadow");
        voyage.travel(-1, 40.0);
        let at = voyage.advance(40.0 + PASSAGE + 0.1, 0.0);
        assert_eq!(Biome::at(at.x, 0.0).a, 8, "one back is the coral garden");
    }

    #[test]
    fn the_depth_changes_over_time_but_stays_off_the_seabed() {
        let mut voyage = Voyage::default();
        let mut lowest = f64::MAX;
        let mut highest = f64::MIN;
        let mut seconds = 0.0;
        while seconds < 60.0 {
            let at = voyage.advance(seconds, 0.0);
            let here = Biome::at(at.x, 0.0);
            if here.w == 0.0 {
                lowest = lowest.min(at.depth);
                highest = highest.max(at.depth);
                assert!(at.altitude >= CLEARANCE - 1e-9);
                assert!(at.altitude <= CEILING[here.a] + 1e-9);
            }
            seconds += 1.0 / 60.0;
        }
        assert!(highest - lowest > 0.05, "the Nautilus should rise and sink");
    }

    /// Wherever the cave's vault is drawn, the Nautilus is under it, however
    /// high it cruised before, and whether it drifts in or is swiped in.
    #[test]
    fn the_nautilus_is_always_under_the_vault() {
        for swipe in [false, true] {
            let mut voyage = Voyage::default();
            // Seed 0: from Atlantis, where it cruises up to a whole unit high.
            let mut seconds = LEG / SPEED * (Biome::leg_of(ATLANTIS) as f64 + 0.3);
            voyage.advance(seconds, 0.0);
            if swipe {
                voyage.travel(1, seconds);
            }
            for _ in 0..(60 * 90) {
                seconds += 1.0 / 60.0;
                let at = voyage.advance(seconds, 0.0);
                if Biome::at(at.x, 0.0).weight(CAVE) >= CAVE_SHOWS {
                    assert!(
                        at.altitude < CAVE_ROOF - 0.1,
                        "{:.2} above the seabed, under a vault at {CAVE_ROOF}",
                        at.altitude
                    );
                }
            }
        }
    }

    #[test]
    fn the_abyss_is_deep() {
        let mut voyage = Voyage::default();
        let seconds = LEG / SPEED * (Biome::leg_of(ABYSS) as f64 + 0.4);
        let at = voyage.advance(seconds, 0.0);
        assert_eq!(Biome::at(at.x, 0.0).a, ABYSS);
        assert!(at.depth > 30.0);
    }
}
