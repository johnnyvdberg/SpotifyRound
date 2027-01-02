//! The sights: what passes the porthole now and then, scheduled from each
//! stop's dice and drawn into the sight layer (`porthole_sights.wgsl`).
//!
//! A stop is dealt two to four, chosen among those that suit its condition
//! and hour, the rare less often, no two big ones at once, and each of them
//! comes by an even chance ([`COMES`]), so some stops have none. Every pose
//! is worked out here each frame from simple curves, and each moving part
//! becomes a [`Shape`]: a quad over the part of the glass it covers, drawn
//! by its kind's own small pipeline, so a
//! sight costs pixels only where it is and no pipeline holds every kind.

use super::{
    Condition, DAWN, DUSK, EYE, HOLD, LENS, MIDDAY, MIST_IN, MIST_OUT, MORNING, NIGHT, SLIDES,
    SUN_RADIUS, WAY, direction, on_level, rolled, scale3,
    scene::Land,
    settings::{Often, Showings},
};
use crate::lens::{Dice, smooth};

/// Shapes a frame may draw (`SHAPES` in the shader).
pub const SHAPES: usize = 32;

/// One shape in the sight layer (`Shape` in the shader): the rectangle of
/// the glass it covers, and what its kind makes of three more.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Shape {
    area: [f32; 4],
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
}

/// The kinds of shape, each its own pipeline, in the order they are
/// drawn, the farthest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Comet,
    Eclipse,
    Fireball,
    Rocket,
    Halo,
    Bow,
    Flash,
    /// What the [`SOFT`] kinds have drawn.
    Soft,
    Glow,
    Ash,
    Volcano,
    Bombs,
    Ember,
    Coast,
    Scenery,
    Town,
    Shine,
    Burst,
    Beams,
    Lanterns,
    Airship,
    Spout,
    Sweep,
    Swept,
    Lighthouse,
    Ghost,
    Ship,
    Berg,
    Arm,
    Floe,
    Bolt,
    Back,
    Splash,
    Fish,
    Bird,
    Bottle,
    Streak,
}

/// Each kind's vertex and fragment entry points, in [`Kind`]'s order.
pub const KINDS: [(&str, &str); 37] = [
    ("vs_sight", "fs_sight_comet"),
    ("vs_sight", "fs_sight_eclipse"),
    ("vs_sight", "fs_sight_fireball"),
    ("vs_sight", "fs_sight_rocket"),
    ("vs_sight", "fs_sight_halo"),
    ("vs_sight", "fs_sight_bow"),
    ("vs_sight", "fs_sight_flash"),
    ("vs_sight", "fs_sight_soft"),
    ("vs_sight", "fs_sight_glow"),
    ("vs_sight", "fs_sight_ash"),
    ("vs_sight", "fs_sight_volcano"),
    ("vs_bomb", "fs_sight_bomb"),
    ("vs_sight", "fs_sight_ember"),
    ("vs_sight", "fs_sight_coast"),
    ("vs_sight", "fs_sight_scenery"),
    ("vs_sight", "fs_sight_town"),
    ("vs_sight", "fs_sight_shine"),
    ("vs_spark", "fs_sight_burst"),
    ("vs_sight", "fs_sight_beams"),
    ("vs_lantern", "fs_sight_lanterns"),
    ("vs_sight", "fs_sight_airship"),
    ("vs_sight", "fs_sight_spout"),
    ("vs_sight", "fs_sight_sweep"),
    ("vs_sight", "fs_sight_swept"),
    ("vs_sight", "fs_sight_lighthouse"),
    ("vs_sight", "fs_sight_ghost"),
    ("vs_sight", "fs_sight_ship"),
    ("vs_sight", "fs_sight_berg"),
    ("vs_arm", "fs_sight_arm"),
    ("vs_sight", "fs_sight_floe"),
    ("vs_sight", "fs_sight_bolt"),
    ("vs_sight", "fs_sight_back"),
    ("vs_sight", "fs_sight_splash"),
    ("vs_sight", "fs_sight_fish"),
    ("vs_bird", "fs_sight_bird"),
    ("vs_sight", "fs_sight_bottle"),
    ("vs_sight", "fs_sight_streak"),
];

/// The kinds that are all soft glow or smoke, which are drawn half as large
/// and laid in the layer by one shape over them all.
pub const SOFT: [usize; 10] = [
    Kind::Fireball as usize,
    Kind::Rocket as usize,
    Kind::Halo as usize,
    Kind::Bow as usize,
    Kind::Glow as usize,
    Kind::Ash as usize,
    Kind::Ember as usize,
    Kind::Beams as usize,
    Kind::Sweep as usize,
    Kind::Swept as usize,
];

impl Kind {
    /// How many quads a shape of this kind is: one over all of it, but for
    /// those made of many small ones, placed by their own vertex shaders.
    const fn quads(self) -> u32 {
        match self {
            Kind::Lanterns => 2 * 230,
            Kind::Burst => 1 + 96,
            Kind::Bombs => 72,
            Kind::Arm => 26 + 1,
            _ => 1,
        }
    }
}

/// What an instance of a kind of many quads is numbered from, a shape
/// (`MANY` in the shader).
const MANY: u32 = 2048;

/// How the frame looks out: the view's roll and pitch (`view` in the
/// shader), how thick the haze over the sea is, a pixel in field units.
pub struct Eye {
    pub view: [f32; 4],
    pub haze: f32,
    pub pixel: f32,
}

impl Eye {
    /// Where a point `at` metres from the eye (x right, y up, z out) is on
    /// the level glass, and how many field units a metre across is there;
    /// none if it is behind or off the glass.
    fn see(&self, at: [f32; 3]) -> Option<([f32; 2], f32)> {
        let (level, ahead) = on_level(at, self.view);
        (ahead >= 0.5).then_some((level, 1.0 / (ahead * LENS)))
    }

    /// Where the direction `bearing` (radians right of straight out) and
    /// `elevation` (its sine) is on the level glass.
    pub fn toward(&self, bearing: f32, elevation: f32) -> Option<[f32; 2]> {
        let d = direction(bearing, elevation.clamp(-1.0, 1.0).asin());
        self.see(scale3(d, 1e3)).map(|(level, _)| level)
    }

    /// The lowest and the highest the horizon is on the glass, a little to
    /// spare.
    pub fn horizon(&self) -> Option<[f32; 2]> {
        let middle = self.toward(0.0, 0.0)?[1];
        let ends = [-1.1, 1.1].map(|x| rolled([x, middle], self.view)[1]);
        Some([ends[0].min(ends[1]) - 0.03, ends[0].max(ends[1]) + 0.03])
    }

    /// The rectangle of the glass that holds the level rectangle `half`
    /// (field units) either side of `level`, turned by the roll, with two
    /// pixels to spare.
    fn area(&self, level: [f32; 2], half: [f32; 2]) -> [f32; 4] {
        let mut out = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let p = rolled(
                [level[0] + sx * half[0], level[1] + sy * half[1]],
                self.view,
            );
            out = [
                out[0].min(p[0]),
                out[1].min(p[1]),
                out[2].max(p[0]),
                out[3].max(p[1]),
            ];
        }
        let spare = self.pixel * 2.0;
        [
            out[0] - spare,
            out[1] - spare,
            out[2] + spare,
            out[3] + spare,
        ]
    }

    /// The haze over `range` metres of sea.
    fn haze(&self, range: f32) -> f32 {
        1.0 - (-range * self.haze).exp()
    }

    /// A shape's anchor (`a` in most kinds): its point on the level glass,
    /// field units a metre there, and the haze over `range` metres.
    fn anchor(&self, level: [f32; 2], k: f32, range: f32) -> [f32; 4] {
        [level[0], level[1], k, self.haze(range)]
    }

    /// A shape of `kind` round `level`, reaching `half` (field units) either
    /// side; none if it is off the glass.
    fn shape(
        &self,
        level: [f32; 2],
        half: [f32; 2],
        a: [f32; 4],
        b: [f32; 4],
        c: [f32; 4],
    ) -> Option<Shape> {
        let area = self.area(level, half);
        let off = area[0] > 1.05 || area[2] < -1.05 || area[1] > 1.05 || area[3] < -1.05;
        (!off).then_some(Shape { area, a, b, c })
    }
}

/// The sights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sight {
    Gulls,
    FlyingFish,
    Ship,
    Lightning,
    ShootingStars,
    GlowingWake,
    Dolphins,
    Whale,
    Albatross,
    Gannets,
    SunDogs,
    Floe,
    Breach,
    Waterspout,
    GreenFlash,
    AuroraSurge,
    Calving,
    Bottle,
    Turtle,
    SharkFin,
    Orcas,
    Puffins,
    StormPetrels,
    Satellite,
    MeteorShower,
    FishingFleet,
    Eclipse,
    Comet,
    Volcano,
    Sunbeams,
    Rainbow,
    IceTower,
    GhostShip,
    Fireworks,
    Lanterns,
    Airship,
    Rocket,
    Lighthouse,
    Kraken,
    Fireball,
}

/// All of them.
#[cfg(test)]
pub fn every() -> impl Iterator<Item = Sight> {
    ABOUT.iter().map(|a| a.sight)
}

/// How many of the sights dealt to the stops come, of every kind alike: the
/// baseline that the settings and a scene's pace go by.
const COMES: f32 = 0.5;

/// How likely a sight is to be there to be seen at all, where it suits: all
/// always, but for what should stay a legend.
fn seldom(sight: Sight) -> f32 {
    match sight {
        Sight::Kraken => 0.06,
        _ => 1.0,
    }
}

impl Sight {
    /// How long it is there at the most: what the ship sails past until it is
    /// past, the others as long as they are given.
    pub fn lasts(self) -> f32 {
        match ABOUT.iter().find(|a| a.sight == self).map(|a| &a.length) {
            Some(Lasts::Passing(_, longest)) => *longest,
            _ => HOLD as f32,
        }
    }

    /// Whether it flashes or streaks, which would strobe with time run fast.
    pub fn flashes(self) -> bool {
        matches!(
            self,
            Sight::Lightning
                | Sight::ShootingStars
                | Sight::MeteorShower
                | Sight::GreenFlash
                | Sight::Fireworks
                | Sight::Rocket
                | Sight::Lighthouse
                | Sight::Fireball
        )
    }
}

/// What a sight needs and how often it comes.
struct About {
    sight: Sight,
    /// The conditions it comes in (a bit for each `Condition::index`).
    conditions: u16,
    /// The parts of the day it comes in.
    when: u8,
    /// How often, against the others; for one all the stop, the chance of
    /// it in a stop that suits it.
    weight: f32,
    /// How long it lasts.
    length: Lasts,
    /// Whether it fills the view, so no other big one may be on at once.
    big: bool,
}

/// How long a sight lasts: between two lengths in seconds, or all the
/// stop (for one that waits on something else, the sun to set, a fish to
/// dart through the wake).
#[derive(Clone, Copy)]
enum Lasts {
    Between(f32, f32),
    /// Likewise, but it lies in the water and the ship sails past it, in at
    /// one side of the glass and out at the other: all of that or none.
    Passing(f32, f32),
    Stop,
}

const fn bits(conditions: &[Condition]) -> u16 {
    let mut out = 0;
    let mut i = 0;
    while i < conditions.len() {
        out |= 1 << conditions[i] as u16;
        i += 1;
    }
    out
}

const DAYLIGHT: u8 = DAWN | MORNING | MIDDAY | super::AFTERNOON | DUSK;
const CLEAR: u16 = bits(&[
    Condition::CalmDawn,
    Condition::TradeWinds,
    Condition::MoonlitNight,
    Condition::HighLatitude,
    Condition::Landfall,
    Condition::Doldrums,
    Condition::StarryNight,
    Condition::Thunderhead,
]);

/// The clear skies but the high latitudes', whose aurora is spectacle enough,
/// and leaves the GPU no room for another that fills the sky.
const CLEAR_SOUTH: u16 = CLEAR & !bits(&[Condition::HighLatitude]);

/// Fair weather, where birds and whales are about.
const FAIR: u16 = bits(&[
    Condition::CalmDawn,
    Condition::TradeWinds,
    Condition::HighLatitude,
    Condition::Landfall,
    Condition::Doldrums,
    Condition::Thunderhead,
]);
/// Fair weather in warm waters.
const WARM: u16 = bits(&[
    Condition::CalmDawn,
    Condition::TradeWinds,
    Condition::Landfall,
    Condition::Doldrums,
]);
/// Cold waters.
const COLD: u16 = bits(&[Condition::HighLatitude, Condition::Snow]);
/// The dark nights, clear of cloud.
const DARK: u16 = bits(&[Condition::MoonlitNight, Condition::StarryNight]);
const SUN_LOW: u8 = DAWN | MORNING | super::AFTERNOON | DUSK;

/// The stormy weathers, where only the hardiest things show.
const STORMY: u16 = bits(&[
    Condition::Gale,
    Condition::Thunderstorm,
    Condition::LightningStorm,
    Condition::Hurricane,
]);

const ABOUT: [About; 40] = [
    About {
        sight: Sight::Fireworks,
        conditions: DARK | bits(&[Condition::Landfall]),
        when: DUSK | NIGHT,
        weight: 0.8,
        length: Lasts::Between(40.0, 60.0),
        big: true,
    },
    About {
        sight: Sight::Lanterns,
        conditions: DARK | bits(&[Condition::Landfall, Condition::CalmDawn]),
        when: DAWN | DUSK | NIGHT,
        weight: 0.8,
        length: Lasts::Between(55.0, 75.0),
        big: true,
    },
    About {
        sight: Sight::Airship,
        conditions: CLEAR_SOUTH,
        when: DAYLIGHT | NIGHT,
        weight: 0.5,
        length: Lasts::Between(60.0, 80.0),
        big: true,
    },
    About {
        sight: Sight::Rocket,
        conditions: CLEAR_SOUTH,
        when: DAWN | DUSK | NIGHT,
        weight: 0.5,
        length: Lasts::Between(45.0, 52.0),
        big: true,
    },
    About {
        sight: Sight::Lighthouse,
        // Not in a hurricane, which leaves the GPU no room for its beams.
        conditions: bits(&[
            Condition::Gale,
            Condition::Thunderstorm,
            Condition::LightningStorm,
            Condition::MoonlitNight,
            Condition::Landfall,
        ]),
        when: DUSK | NIGHT,
        weight: 1.5,
        length: Lasts::Between(60.0, 80.0),
        big: true,
    },
    About {
        sight: Sight::Kraken,
        conditions: STORMY,
        when: DAYLIGHT | NIGHT,
        weight: 0.5,
        length: Lasts::Between(26.0, 34.0),
        big: true,
    },
    About {
        sight: Sight::Fireball,
        conditions: CLEAR_SOUTH,
        when: NIGHT,
        weight: 0.7,
        length: Lasts::Between(9.0, 10.0),
        big: true,
    },
    // The great ones, that fill the glass.
    About {
        sight: Sight::Sunbeams,
        conditions: bits(&[
            Condition::Squall,
            Condition::Gale,
            Condition::Snow,
            Condition::Thunderstorm,
        ]),
        when: DAYLIGHT,
        weight: 3.0,
        length: Lasts::Between(45.0, 70.0),
        big: false,
    },
    About {
        sight: Sight::Rainbow,
        conditions: bits(&[Condition::Squall, Condition::Thunderstorm]),
        when: DAYLIGHT,
        weight: 2.0,
        length: Lasts::Between(40.0, 60.0),
        big: false,
    },
    About {
        sight: Sight::IceTower,
        conditions: COLD,
        when: DAYLIGHT,
        weight: 1.6,
        length: Lasts::Passing(78.0, 84.0),
        big: true,
    },
    About {
        sight: Sight::Volcano,
        conditions: DARK | bits(&[Condition::Landfall]),
        when: DUSK | NIGHT,
        weight: 0.3,
        length: Lasts::Stop,
        big: true,
    },
    About {
        sight: Sight::Comet,
        conditions: CLEAR_SOUTH,
        when: NIGHT,
        weight: 0.3,
        length: Lasts::Stop,
        big: false,
    },
    // In the stops with the sun well up and still in the window, before the
    // moon is out ([`ECLIPSED`]).
    About {
        sight: Sight::Eclipse,
        conditions: CLEAR,
        when: super::AFTERNOON,
        weight: 0.4,
        length: Lasts::Stop,
        big: true,
    },
    About {
        sight: Sight::GhostShip,
        conditions: bits(&[Condition::Fog, Condition::Gale]),
        when: DAWN | DUSK | NIGHT,
        weight: 0.5,
        length: Lasts::Between(50.0, 70.0),
        big: true,
    },
    About {
        sight: Sight::GlowingWake,
        conditions: DARK,
        when: NIGHT,
        weight: 1.0,
        length: Lasts::Stop,
        big: false,
    },
    About {
        sight: Sight::Gulls,
        conditions: FAIR,
        when: DAYLIGHT,
        weight: 3.0,
        length: Lasts::Between(40.0, 70.0),
        big: false,
    },
    About {
        sight: Sight::FlyingFish,
        conditions: bits(&[Condition::TradeWinds]),
        when: DAYLIGHT,
        weight: 3.0,
        length: Lasts::Between(14.0, 22.0),
        big: false,
    },
    About {
        sight: Sight::Ship,
        conditions: bits(&[
            Condition::CalmDawn,
            Condition::TradeWinds,
            Condition::Squall,
            Condition::Fog,
            Condition::MoonlitNight,
            Condition::HighLatitude,
            Condition::Landfall,
            Condition::Doldrums,
            Condition::StarryNight,
            Condition::Snow,
            Condition::Thunderhead,
        ]),
        when: DAYLIGHT | NIGHT,
        weight: 2.0,
        length: Lasts::Between(80.0, 90.0),
        big: true,
    },
    About {
        sight: Sight::Lightning,
        conditions: bits(&[
            Condition::TradeWinds,
            Condition::MoonlitNight,
            Condition::CalmDawn,
            Condition::Thunderhead,
        ]),
        when: NIGHT,
        weight: 1.5,
        length: Lasts::Between(25.0, 40.0),
        big: false,
    },
    About {
        sight: Sight::ShootingStars,
        conditions: CLEAR,
        when: NIGHT,
        weight: 3.0,
        length: Lasts::Between(30.0, 50.0),
        big: false,
    },
    About {
        sight: Sight::Satellite,
        conditions: DARK,
        when: NIGHT,
        weight: 2.0,
        length: Lasts::Between(45.0, 70.0),
        big: false,
    },
    About {
        sight: Sight::StormPetrels,
        conditions: bits(&[
            Condition::Gale,
            Condition::Squall,
            Condition::Thunderstorm,
            Condition::Hurricane,
            Condition::LightningStorm,
        ]),
        when: DAYLIGHT,
        weight: 2.0,
        length: Lasts::Between(25.0, 40.0),
        big: false,
    },
    About {
        sight: Sight::Puffins,
        conditions: COLD,
        when: DAYLIGHT,
        weight: 1.6,
        length: Lasts::Between(20.0, 30.0),
        big: false,
    },
    // The uncommon.
    About {
        sight: Sight::Turtle,
        conditions: WARM,
        when: DAYLIGHT,
        weight: 1.0,
        length: Lasts::Passing(11.0, 14.0),
        big: false,
    },
    About {
        sight: Sight::FishingFleet,
        conditions: DARK | bits(&[Condition::CalmDawn]),
        when: NIGHT | DAWN,
        weight: 1.0,
        length: Lasts::Between(70.0, 90.0),
        big: true,
    },
    About {
        sight: Sight::Orcas,
        conditions: COLD,
        when: DAYLIGHT,
        weight: 0.7,
        length: Lasts::Between(35.0, 50.0),
        big: true,
    },
    About {
        sight: Sight::SharkFin,
        conditions: bits(&[Condition::Doldrums, Condition::TradeWinds]),
        when: DAYLIGHT,
        weight: 0.6,
        length: Lasts::Between(30.0, 45.0),
        big: false,
    },
    About {
        sight: Sight::Dolphins,
        conditions: WARM,
        when: DAYLIGHT,
        weight: 1.2,
        length: Lasts::Between(20.0, 32.0),
        big: false,
    },
    About {
        sight: Sight::Whale,
        conditions: FAIR,
        when: DAYLIGHT,
        weight: 0.9,
        length: Lasts::Between(45.0, 65.0),
        big: true,
    },
    About {
        sight: Sight::Albatross,
        conditions: bits(&[
            Condition::Gale,
            Condition::Squall,
            Condition::HighLatitude,
            Condition::Snow,
        ]),
        when: DAYLIGHT,
        weight: 1.2,
        length: Lasts::Between(30.0, 45.0),
        big: false,
    },
    About {
        sight: Sight::Gannets,
        conditions: FAIR,
        when: DAYLIGHT,
        weight: 1.0,
        length: Lasts::Between(25.0, 40.0),
        big: false,
    },
    About {
        sight: Sight::SunDogs,
        conditions: bits(&[Condition::Squall, Condition::HighLatitude, Condition::Snow]),
        when: SUN_LOW,
        weight: 1.2,
        length: Lasts::Between(50.0, 80.0),
        big: false,
    },
    About {
        sight: Sight::Floe,
        conditions: COLD,
        when: DAYLIGHT,
        weight: 1.5,
        length: Lasts::Passing(30.0, 38.0),
        big: true,
    },
    // The rare.
    About {
        sight: Sight::MeteorShower,
        conditions: DARK,
        when: NIGHT,
        weight: 0.35,
        length: Lasts::Between(60.0, 80.0),
        big: false,
    },
    About {
        sight: Sight::Breach,
        conditions: FAIR,
        when: DAYLIGHT,
        weight: 0.3,
        length: Lasts::Between(20.0, 30.0),
        big: true,
    },
    About {
        sight: Sight::Waterspout,
        conditions: bits(&[Condition::Squall]),
        when: DAYLIGHT,
        weight: 0.4,
        length: Lasts::Between(50.0, 70.0),
        big: true,
    },
    About {
        sight: Sight::GreenFlash,
        conditions: FAIR,
        when: DAWN | DUSK,
        weight: 0.3,
        length: Lasts::Stop,
        big: false,
    },
    About {
        sight: Sight::AuroraSurge,
        conditions: bits(&[Condition::HighLatitude]),
        when: NIGHT,
        weight: 0.5,
        length: Lasts::Between(50.0, 70.0),
        big: false,
    },
    About {
        sight: Sight::Calving,
        conditions: bits(&[Condition::HighLatitude]),
        when: DAYLIGHT,
        weight: 0.4,
        length: Lasts::Between(15.0, 20.0),
        big: false,
    },
    About {
        sight: Sight::Bottle,
        conditions: WARM,
        when: DAYLIGHT,
        weight: 0.15,
        length: Lasts::Passing(12.0, 15.0),
        big: false,
    },
];

/// A sight in a stop: when it starts and how long it lasts (seconds into
/// the stop), and its own dice.
#[derive(Clone, Copy, Debug)]
pub struct Planned {
    pub sight: Sight,
    pub start: f32,
    pub length: f32,
    pub seed: u64,
}

/// How high the sun stands (radians) in the middle of a stop that may have an
/// eclipse: in the window all through it.
const ECLIPSED: std::ops::Range<f32> = 0.12..0.46;

/// Whether `sight` is light all over the sky, of which there is one at a time:
/// each covers most of the glass, and a rainbow stands across from the sun
/// that the others are about.
fn fills_the_sky(sight: Sight) -> bool {
    matches!(sight, Sight::Sunbeams | Sight::Rainbow | Sight::SunDogs)
}

/// The sights of stop `stop` of the visit with `seed`, under `condition`
/// at the part of the day `part`: two to four that suit it, no two big ones
/// at once nor two that fill the sky, all between the mists; and on a
/// moonlit night the glowing wake, all the stop. Of all these [`COMES`] is
/// the share that does come.
///
/// `sun` is how high the sun stands in the stop's middle, and `showings` how
/// often each sight is to show.
pub fn plan(
    seed: u64,
    stop: i64,
    condition: Condition,
    part: u8,
    sun: f32,
    showings: &Showings,
) -> Vec<Planned> {
    let pace = showings.pace().times();
    let mut dice = Dice::new(seed ^ (stop as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f));
    let suits = |a: &&About| a.conditions & (1 << condition as u16) != 0 && a.when & part != 0;
    let mut out = Vec::new();
    // Those that wait all the stop on something, each by its chance.
    let mut filled = false;
    for about in ABOUT.iter().filter(suits) {
        if matches!(about.length, Lasts::Stop)
            && dice.next() < pace * showings.sight(about.sight).chance(about.weight)
        {
            if about.big && filled || about.sight == Sight::Eclipse && !ECLIPSED.contains(&sun) {
                continue;
            }
            filled |= about.big;
            out.push(Planned {
                sight: about.sight,
                start: 0.0,
                length: HOLD as f32,
                seed: dice.next().to_bits() as u64 ^ stop as u64,
            });
        }
    }
    // Each with its weight. Those of legend are mostly not there to be taken,
    // however little else suits a storm.
    let mut suited: Vec<(&About, f32)> = Vec::new();
    for about in ABOUT.iter().filter(suits) {
        if matches!(about.length, Lasts::Stop) || about.big && filled {
            continue;
        }
        let often = showings.sight(about.sight);
        let chance = pace.max(1.0) * often.chance(seldom(about.sight));
        if often != Often::Off && (chance >= 1.0 || dice.next() < chance) {
            suited.push((about, often.times() * about.weight));
        }
    }
    let usual = 2 + (dice.next() * 3.0) as usize;
    let mut wanted = (usual as f32 * pace).round() as usize;
    let closer = pace.max(1.0);
    let close = HOLD as f32 - MIST_IN - 1.0;
    let mut at = MIST_OUT + 1.0 + dice.range(0.0, 45.0) / closer;
    let mut big_until = 0.0f32;
    let mut sky_until = 0.0f32;
    while wanted > 0 && !suited.is_empty() {
        // Weighted, without taking one twice.
        let total: f32 = suited.iter().map(|a| a.1).sum();
        let mut pick = dice.next() * total;
        let mut chosen = suited.len() - 1;
        for (i, (_, weight)) in suited.iter().enumerate() {
            if pick < *weight {
                chosen = i;
                break;
            }
            pick -= weight;
        }
        let (about, _) = suited.remove(chosen);
        let (shortest, longest, sailed) = match about.length {
            Lasts::Between(shortest, longest) => (shortest, longest, false),
            Lasts::Passing(shortest, longest) => (shortest, longest, true),
            Lasts::Stop => continue,
        };
        // Those the ship sails past need the time for it, so start in time.
        let mut start = if sailed { at.min(close - shortest) } else { at };
        if about.big {
            start = start.max(big_until);
        }
        if fills_the_sky(about.sight) {
            start = start.max(sky_until);
        }
        let length = dice.range(shortest, longest).min(close - start);
        if length < shortest * if sailed { 1.0 } else { 0.5 } {
            continue;
        }
        if about.big {
            big_until = start + length;
        }
        if fills_the_sky(about.sight) {
            sky_until = start + length;
        }
        out.push(Planned {
            sight: about.sight,
            start,
            length,
            seed: dice.next().to_bits() as u64 ^ stop as u64,
        });
        wanted -= 1;
        at += dice.range(8.0, 30.0) / closer;
    }
    // Last, so that every kind is thinned alike, however few suit the stop.
    out.retain(|_| dice.next() < COMES);
    out
}

/// What a frame's sights need besides the eye: seconds on the voyage's
/// clock, how much ships' lamps show, where the sun is, and what stands on
/// the horizon (as [`landmark`] takes it).
pub struct Look<'a> {
    pub clock: f64,
    pub lamps: f32,
    pub sun: [f32; 3],
    pub scenery: &'a [[f32; 4]],
    /// How high the wave over the glass stands on it, from y (`Params::green`).
    pub wave: f32,
    /// How far what stands on the horizon has slid, radians to the right, as
    /// one stop's gives way to the next's; and how much there is of what is
    /// there all the stop.
    pub slid: f32,
    pub settled: f32,
}

impl Planned {
    /// This sight's shapes `age` seconds after it started.
    pub fn shapes(&self, age: f32, eye: &Eye, look: &Look, out: &mut Vec<(Kind, Shape)>) {
        if age < 0.0 || age > self.length {
            return;
        }
        let mut dice = Dice::new(self.seed);
        let t = look.clock as f32;
        // Comes in and goes over its first and last seconds.
        let shown = smooth(0.0, 3.0, age) * smooth(self.length, self.length - 3.0, age);
        match self.sight {
            Sight::Gulls => gulls(age, self.length, &mut dice, eye, out),
            Sight::FlyingFish => flying_fish(age, &mut dice, eye, out),
            Sight::Ship => ship(age, self.length, t, look.lamps, &mut dice, eye, out),
            Sight::Lightning => lightning(age, self.length, &mut dice, eye, out),
            Sight::ShootingStars => shooting_stars(age, self.length, &mut dice, eye, out),
            Sight::GlowingWake => glowing_wake(age, &mut dice, eye, out),
            Sight::Dolphins => dolphins(age, self.length, &mut dice, eye, out),
            Sight::Whale => whale(age, self.length, &mut dice, eye, out),
            Sight::Albatross => albatross(age, self.length, &mut dice, eye, out),
            Sight::Gannets => gannets(age, self.length, &mut dice, eye, out),
            Sight::SunDogs => sun_dogs(shown, look.sun, eye, out),
            Sight::Floe => floe(age, &mut dice, eye, out),
            Sight::Breach => breach(age, &mut dice, eye, out),
            Sight::Waterspout => waterspout(age, self.length, t, &mut dice, eye, out),
            Sight::GreenFlash => green_flash(look.sun, eye, out),
            Sight::AuroraSurge => {}
            Sight::Calving => calving(age, &mut dice, look.scenery, eye, out),
            Sight::Bottle => bottle(age, self.length, t, &mut dice, eye, out),
            Sight::Turtle => turtle(age, self.length, &mut dice, eye, out),
            Sight::SharkFin => shark_fin(age, self.length, &mut dice, eye, out),
            Sight::Orcas => orcas(age, self.length, &mut dice, eye, out),
            Sight::Puffins => puffins(age, self.length, &mut dice, eye, out),
            Sight::StormPetrels => storm_petrels(age, self.length, &mut dice, eye, out),
            Sight::Satellite => satellite(age, self.length, &mut dice, eye, out),
            Sight::MeteorShower => meteor_shower(age, self.length, &mut dice, eye, out),
            Sight::FishingFleet => {
                fishing_fleet(age, self.length, t, look.lamps, &mut dice, eye, out)
            }
            Sight::Eclipse => self.eclipse(age, look.sun, &mut dice, eye, out),
            Sight::Comet => comet(look.settled, &mut dice, eye, out),
            Sight::Volcano => volcano(t, look.slid, &mut dice, eye, out),
            Sight::Sunbeams => sunbeams(t, age, self.length, &mut dice, eye, out),
            Sight::Rainbow => rainbow(age, self.length, &mut dice, eye, out),
            Sight::IceTower => ice_tower(age, self.length, &mut dice, eye, out),
            Sight::GhostShip => ghost_ship(age, self.length, t, &mut dice, eye, out),
            Sight::Fireworks => fireworks(age, self.length, t, &mut dice, eye, out),
            Sight::Lanterns => lanterns(age, self.length, &mut dice, eye, out),
            Sight::Airship => airship(age, self.length, t, look.lamps, &mut dice, eye, out),
            Sight::Rocket => rocket(age, self.length, &mut dice, eye, out),
            Sight::Lighthouse => lighthouse(age, self.length, t, look.wave, &mut dice, eye, out),
            Sight::Kraken => kraken(age, self.length, &mut dice, eye, out),
            Sight::Fireball => fireball(age, &mut dice, eye, out),
        }
    }

    /// How much more than usual the aurora shows, `age` seconds after
    /// this sight started: brightening over a minute and dying away.
    pub fn surge(&self, age: f32) -> f32 {
        if self.sight != Sight::AuroraSurge || !(0.0..self.length).contains(&age) {
            return 0.0;
        }
        let rise = (std::f32::consts::PI * age / self.length).sin();
        rise * rise * (0.85 + 0.15 * (age * 0.7).sin())
    }

    /// How far off the sun's middle the moon's is, in the sun's radii, `age`
    /// seconds into an eclipse: in from one side, over it for a quarter of
    /// the time, and off the other.
    fn moon_off(&self, age: f32) -> f32 {
        let v = 2.0 * age / self.length - 1.0;
        v.signum() * (v.abs() - 0.25).max(0.0) / 0.75 * 2.6
    }

    /// How dark an eclipse has made the day, 0 to 1 at its height, `age`
    /// seconds after this sight started, with the sun at `sun`; and how much
    /// larger than usual the sun looms for it.
    pub fn darkness(&self, age: f32, sun: [f32; 3]) -> (f32, f32) {
        let in_view = smooth(0.54, 0.5, sun[1]);
        if self.sight != Sight::Eclipse || !(0.0..self.length).contains(&age) || in_view <= 0.0 {
            return (0.0, 0.0);
        }
        // The light goes slowly, then all at once.
        let dark = smooth(1.5, 0.0, self.moon_off(age).abs());
        let near = smooth(0.0, 14.0, age) * smooth(self.length, self.length - 14.0, age);
        (dark * dark * in_view, near * in_view)
    }

    /// The moon crossing the sun, the corona round them while it is covered,
    /// and the brightest stars out.
    fn eclipse(
        &self,
        age: f32,
        sun: [f32; 3],
        dice: &mut Dice,
        eye: &Eye,
        out: &mut Vec<(Kind, Shape)>,
    ) {
        let (dark, near) = self.darkness(age, sun);
        if near <= 0.0 {
            return;
        }
        let Some((level, _)) = eye.see(scale3(sun, 1e3)) else {
            return;
        };
        let half = sun_radius(near, 1.0) * 9.0 / LENS;
        if let Some(shape) = eye.shape(
            level,
            [half, half],
            [level[0], level[1], self.moon_off(age), dark],
            [dice.range(0.0, 100.0), 0.0, 0.0, 0.0],
            [0.0; 4],
        ) {
            out.push((Kind::Eclipse, shape));
        }
        let out_now = smooth(0.8, 1.0, dark);
        if out_now > 0.0 {
            for i in 0..7 {
                let Some(at) = eye.toward(dice.range(-0.45, 0.45), dice.range(0.12, 0.55)) else {
                    continue;
                };
                let bright = if i == 0 { 1.4 } else { dice.range(0.15, 0.5) };
                let width = eye.pixel * if i == 0 { 1.6 } else { 1.1 };
                let look = [width, bright * out_now, 0.0];
                streak(at, at, width * 4.0, look, [0.9, 0.95, 1.0], eye, out);
            }
        }
    }

    /// The log's words for it.
    pub fn words(&self) -> String {
        let mut dice = Dice::new(self.seed);
        match self.sight {
            Sight::Gulls => "Gulls following the ship".into(),
            Sight::FlyingFish => "Flying fish off the bow".into(),
            Sight::Ship => {
                let (kind, _) = ship_kind(&mut dice);
                [
                    "A barque under sail",
                    "A steamer passing",
                    "A trawler working",
                ][kind]
                    .into()
            }
            Sight::Lightning => "Lightning far off".into(),
            Sight::ShootingStars => "Shooting stars".into(),
            Sight::GlowingWake => "The wake glowing green".into(),
            Sight::Dolphins => "Dolphins alongside".into(),
            Sight::Whale => "A whale blowing".into(),
            Sight::Albatross => "An albatross following".into(),
            Sight::Gannets => "Gannets diving".into(),
            Sight::SunDogs => "Sun dogs either side of the sun".into(),
            Sight::Floe => if dice.next() < 0.5 {
                "Seals hauled out on a floe"
            } else {
                "Penguins on a floe"
            }
            .into(),
            Sight::Breach => "A whale breaching".into(),
            Sight::Waterspout => "A waterspout under the squall".into(),
            Sight::GreenFlash => "The green flash".into(),
            Sight::AuroraSurge => "The aurora flaring".into(),
            Sight::Calving => "An iceberg calving".into(),
            Sight::Bottle => "A bottle drifting past".into(),
            Sight::Turtle => "A turtle coming up to breathe".into(),
            Sight::SharkFin => "A shark's fin cutting the water".into(),
            Sight::Orcas => "Orcas passing".into(),
            Sight::Puffins => "Puffins whirring past".into(),
            Sight::StormPetrels => "Storm petrels over the crests".into(),
            Sight::Satellite => "A satellite crossing the stars".into(),
            Sight::MeteorShower => "A meteor shower".into(),
            Sight::FishingFleet => "A fishing fleet's lights".into(),
            Sight::Eclipse => "The sun eclipsed".into(),
            Sight::Comet => "A great comet".into(),
            Sight::Volcano => "A volcano erupting".into(),
            Sight::Sunbeams => "The sun breaking through".into(),
            Sight::Rainbow => "A double rainbow".into(),
            Sight::IceTower => "A great iceberg close by".into(),
            Sight::GhostShip => "The Flying Dutchman".into(),
            Sight::Fireworks => "Fireworks over a harbour".into(),
            Sight::Lanterns => "Sky lanterns rising".into(),
            Sight::Airship => "An airship passing".into(),
            Sight::Rocket => "A rocket going up".into(),
            Sight::Lighthouse => "A lighthouse on its rock".into(),
            Sight::Kraken => "The kraken!".into(),
            Sight::Fireball => "A fireball".into(),
        }
    }
}

/// The sun's radius when an eclipse has it loom by `near`: larger than life,
/// or the corona's detail would be lost.
/// So it is as it rises and sets, at `elevation`, as it looks to the eye.
pub fn sun_radius(near: f32, elevation: f32) -> f32 {
    let low = smooth(0.22, 0.0, elevation) * (1.0 - near);
    SUN_RADIUS * (1.0 + 0.8 * near + 0.7 * low)
}

/// The middle and half the size, on the level glass, of all of the view from
/// the elevation `low` (its sine) up.
fn above(low: f32, eye: &Eye) -> Option<([f32; 2], [f32; 2])> {
    let low = eye.toward(0.0, low)?[1].max(-1.0);
    // A little past the rim, where the window rolls.
    Some(([0.0, (1.1 + low) * 0.5], [1.05, (1.1 - low) * 0.5]))
}

/// `shape`, which fills much of the glass, in strips across it no longer than
/// the round glass is there: a quad's corners past the rim are not drawn.
fn strips(shape: Shape) -> impl Iterator<Item = Shape> {
    const STRIPS: usize = 6;
    // The bevel shows a little past the rim.
    const RIM: f32 = 1.055;
    let [left, low, right, high] = shape.area;
    let at = move |i: usize| low + (high - low) * i as f32 / STRIPS as f32;
    (0..STRIPS).filter_map(move |i| {
        let (low, high) = (at(i), at(i + 1));
        // Where it comes nearest the middle, the glass is widest.
        let near = 0f32.clamp(low, high);
        let wide = (RIM * RIM - near * near).max(0.0).sqrt();
        let area = [left.max(-wide), low, right.min(wide), high];
        (area[0] < area[2]).then_some(Shape { area, ..shape })
    })
}

/// A great comet hanging over the sea, its tails streaming up away from the
/// sun: a straight blue one of gas, a broad curved one of dust.
fn comet(shown: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let Some(head) = eye.toward(dice.range(0.1, 0.24), dice.range(0.15, 0.22)) else {
        return;
    };
    // Leaning to the left, clear of the Milky Way's core.
    let lean = dice.range(0.25, 0.5);
    let size = dice.range(0.85, 1.0);
    let (s, c) = lean.sin_cos();
    let middle = [head[0] - s * size * 0.5, head[1] + c * size * 0.5];
    if let Some(shape) = eye.shape(
        middle,
        [size * 0.55, size * 0.62],
        [head[0], head[1], -s, c],
        [size, dice.range(0.0, 100.0), shown, 0.0],
        [0.0; 4],
    ) {
        out.push((Kind::Comet, shape));
    }
}

/// How long since the volcano last burst out, seconds, and how hard, 0..1: now
/// and then, never twice alike, and not before the last has fallen back.
fn burst(t: f32, seed: f32) -> (f32, f32) {
    const APART: f32 = 7.5;
    const LATE: f32 = 3.8;
    let of = |n: f32| {
        let mut dice = Dice::new(u64::from(n.to_bits()) ^ (u64::from(seed.to_bits()) << 32));
        let late = dice.range(0.0, LATE);
        // Some only a cough.
        let hard = dice.next();
        (t - n * APART - late, 0.25 + 0.75 * hard)
    };
    let n = (t / APART).floor();
    let (since, hard) = of(n);
    if since >= 0.0 {
        (since, hard)
    } else {
        of(n - 1.0)
    }
}

/// A volcano on the horizon in eruption: bursts of fire from its crater,
/// lava down its flanks, its ash lit from below, all of it in the sea.
fn volcano(t: f32, slid: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let bearing = dice.range(0.1, 0.25) * dice.sign() + slid;
    let half = dice.range(0.3, 0.36);
    let height = dice.range(0.13, 0.17);
    let seed = dice.range(0.0, 100.0);
    // Lightning in the ash, now and then: how bright, and how high.
    let strike = (t * 1.7).floor();
    let mut bolt = Dice::new(u64::from(strike.to_bits()) ^ (u64::from(seed.to_bits()) << 32));
    let flash = if bolt.next() > 0.8 {
        (-(t * 1.7 - strike) * 5.0).exp()
    } else {
        0.0
    };
    let a = [bearing, half, height, t % 1000.0];
    let (since, hard) = burst(t, seed);
    let b = [seed, since, hard, 0.0];
    let c = [flash, 0.10 + 0.1 * bolt.next(), 0.0, 0.0];
    let vent = height * 0.84;
    // What a burst throws up, while any of it glows.
    if since < 5.0
        && let (Some(at), Some(up)) = (eye.toward(bearing, vent), eye.toward(bearing, vent + 0.1))
    {
        let scale = (up[1] - at[1]) / 0.1;
        // (All of it within its area: `band`.)
        let half = [0.2 * scale, 0.16 * scale];
        if let Some(shape) = eye.shape(at, half, [at[0], at[1], scale, 0.0], b, [0.0; 4]) {
            out.push((Kind::Bombs, shape));
        }
    }
    // Each from and to: radians from the crater, the sine of an elevation.
    for (kind, [x0, x1], [e0, e1]) in [
        (Kind::Glow, [-0.31, 0.31], [0.0, vent + 0.38]),
        (Kind::Ash, [-0.08, 0.48], [vent - 0.02, vent + 0.43]),
        (Kind::Volcano, [-half, half], [0.0, height]),
        (Kind::Ember, [-0.27, 0.27], [-0.2, 0.0]),
    ] {
        let mut low = [f32::MAX; 2];
        let mut high = [f32::MIN; 2];
        for (x, e) in [(x0, e0), (x0, e1), (x1, e0), (x1, e1), (0.0, e0), (0.0, e1)] {
            let Some(at) = eye.toward(bearing + x, e) else {
                return;
            };
            for k in 0..2 {
                low[k] = low[k].min(at[k] - 0.004);
                high[k] = high[k].max(at[k] + 0.004);
            }
        }
        let middle = [(low[0] + high[0]) * 0.5, (low[1] + high[1]) * 0.5];
        let size = [(high[0] - low[0]) * 0.5, (high[1] - low[1]) * 0.5];
        if let Some(shape) = eye.shape(middle, size, a, b, c) {
            out.push((kind, shape));
        }
    }
}

/// The sun breaking through the cloud: shafts fanning down from a rift above
/// the window, wandering, and the sea shining where they come down.
fn sunbeams(
    t: f32,
    age: f32,
    length: f32,
    dice: &mut Dice,
    eye: &Eye,
    out: &mut Vec<(Kind, Shape)>,
) {
    let shown = smooth(0.0, 10.0, age) * smooth(length, length - 10.0, age);
    let bearing = dice.range(-0.35, 0.35);
    let (Some(rift), Some((middle, half)), Some(horizon)) = (
        eye.toward(bearing, 0.8),
        above(-0.25, eye),
        eye.toward(0.0, 0.0),
    ) else {
        return;
    };
    if let Some(mut shape) = eye.shape(
        middle,
        half,
        [rift[0], rift[1], horizon[1], shown],
        [dice.range(0.0, 100.0), t % 1000.0, 0.0, 0.0],
        [0.0; 4],
    ) {
        // Where it fades out by, whatever strip.
        shape.b[2] = shape.area[1];
        out.extend(strips(shape).map(|s| (Kind::Beams, s)));
    }
}

/// A double rainbow, one foot of it on the sea, the rest arching out of the
/// window. The sun is behind the cloud here, so nothing gives away that it
/// stands on the wrong side for it.
fn rainbow(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let shown = smooth(0.0, 12.0, age) * smooth(length, length - 12.0, age);
    let middle_of_it = direction(dice.range(0.36, 0.5) * dice.sign(), dice.range(-0.2, -0.12));
    let Some((middle, half)) = above(-0.06, eye) else {
        return;
    };
    if let Some(shape) = eye.shape(
        middle,
        half,
        [middle_of_it[0], middle_of_it[1], middle_of_it[2], shown],
        [dice.range(0.0, 100.0), 0.0, 0.0, 0.0],
        [0.0; 4],
    ) {
        out.extend(strips(shape).map(|s| (Kind::Bow, s)));
    }
}

/// A great iceberg going by a few cables off: spires over an arch worn
/// through it, blue inside, its foot glowing green under the water.
fn ice_tower(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    // Drawn as one this much further off and larger, which looks the same.
    const NEAR: f32 = 2.6;
    let z = dice.range(230.0, 280.0) / NEAR;
    let height = dice.range(62.0, 76.0);
    let half = dice.range(75.0, 90.0);
    let Some((level, k)) = eye.see([passed(age, length), -EYE, z]) else {
        return;
    };
    let k = k / NEAR;
    // As much below the water as above, for its reflection.
    if let Some(shape) = eye.shape(
        level,
        [half * k * 1.05, height * k * 1.1],
        [level[0], level[1], k, eye.haze(z * NEAR) * 0.6],
        [half, height, dice.range(0.0, 100.0), 0.0],
        [0.0; 4],
    ) {
        out.push((Kind::Berg, shape));
    }
}

/// The Flying Dutchman: a barque alight with no lamp, coming out of the fog
/// and gone into it again.
fn ghost_ship(
    age: f32,
    length: f32,
    t: f32,
    dice: &mut Dice,
    eye: &Eye,
    out: &mut Vec<(Kind, Shape)>,
) {
    let z = dice.range(170.0, 210.0);
    let way = dice.sign();
    let size = 62.0;
    let shown = smooth(0.0, 14.0, age) * smooth(length, length - 14.0, age);
    let x = crossing(reach(z) * 0.45, way, age / length);
    let rolls = 0.030 * (t * 0.55).sin() + 0.012;
    let burns = 0.86 + 0.14 * (t * 1.3 + 2.0 * (t * 0.7).sin()).sin();
    let Some((level, k)) = eye.see([x, -EYE + 1.5 * (t * 0.5).sin(), z]) else {
        return;
    };
    if let Some(shape) = eye.shape(
        level,
        [size * 0.72 * k, size * 0.86 * k],
        [level[0], level[1], k, 0.0],
        [way, shown, size, t % 1000.0],
        [dice.range(0.0, 100.0), rolls, burns, 0.0],
    ) {
        out.push((Kind::Ghost, shape));
    }
}

/// Fireworks over a harbour town on the horizon: a shell up every second or
/// so, bursting, its light in the sea below it, and a volley to end.
fn fireworks(
    age: f32,
    length: f32,
    t: f32,
    dice: &mut Dice,
    eye: &Eye,
    out: &mut Vec<(Kind, Shape)>,
) {
    const COLOURS: [[f32; 3]; 7] = [
        [1.0, 0.25, 0.15],
        [1.0, 0.7, 0.25],
        [0.3, 1.0, 0.4],
        [0.3, 0.55, 1.0],
        [0.9, 0.35, 1.0],
        [0.35, 0.95, 1.0],
        [1.0, 0.9, 0.75],
    ];
    let bearing = dice.range(-0.2, 0.2);
    let shown = smooth(0.0, 3.0, age) * smooth(length, length - 3.0, age);
    let Some(town) = eye.toward(bearing, 0.0) else {
        return;
    };
    if let Some(shape) = eye.shape(
        town,
        [0.5, 0.16],
        [town[0], town[1], shown, t % 1000.0],
        [dice.range(0.0, 100.0), 0.0, 0.0, 0.0],
        [0.0; 4],
    ) {
        out.push((Kind::Town, shape));
    }
    let mut at = 1.5;
    while at < length - 4.0 {
        let finale = at > length - 12.0;
        let c = COLOURS[((dice.next() * 7.0) as usize).min(6)];
        let b = bearing + dice.range(-0.2, 0.2);
        let e = dice.range(0.17, 0.42);
        let size = dice.range(0.16, 0.3);
        let seed = dice.range(0.0, 100.0);
        let willow = dice.next() < 0.3;
        let rise = 1.0;
        let since = age - at;
        at += dice.range(0.5, 1.8) * if finale { 0.4 } else { 1.0 };
        if !(0.0..rise + 3.2).contains(&since) {
            continue;
        }
        let (Some(from), Some(to)) = (eye.toward(bearing, 0.004), eye.toward(b, e)) else {
            continue;
        };
        if since < rise {
            // The shell going up, slowing.
            let place = |u: f32| {
                let u = 1.0 - (1.0 - u) * (1.0 - u);
                [
                    from[0] + (to[0] - from[0]) * u,
                    from[1] + (to[1] - from[1]) * u,
                ]
            };
            let (h, tail) = (place(since / rise), place((since / rise - 0.12).max(0.0)));
            let width = eye.pixel * 1.3;
            streak(
                h,
                tail,
                width * 4.0,
                [width, 0.7, 0.0],
                [1.0, 0.8, 0.5],
                eye,
                out,
            );
            continue;
        }
        let burst = since - rise;
        let kind = if willow { 1.0 } else { 0.0 };
        if let Some(shape) = eye.shape(
            to,
            [size * 1.15, size * 1.35],
            [to[0], to[1], size, burst],
            [c[0], c[1], c[2], seed],
            [kind, 0.0, 0.0, 0.0],
        ) {
            out.push((Kind::Burst, shape));
        }
        // Its light in the sea.
        let under = [to[0], town[1] - 0.24];
        if let Some(shape) = eye.shape(
            under,
            [size * 1.1, 0.24],
            [to[0], town[1], size, burst],
            [c[0], c[1], c[2], seed],
            [0.0; 4],
        ) {
            out.push((Kind::Shine, shape));
        }
    }
}

/// Paper lanterns let go from boats far off, hundreds of them drifting up
/// and downwind, and their lights in the water.
fn lanterns(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let shown = smooth(0.0, 12.0, age) * smooth(length, length - 10.0, age);
    let (Some((middle, half)), Some(horizon)) = (above(-0.42, eye), eye.toward(0.0, 0.0)) else {
        return;
    };
    if let Some(shape) = eye.shape(
        middle,
        half,
        [horizon[1], shown, age + 40.0, dice.sign()],
        [dice.range(0.0, 100.0), age, 0.0, 0.0],
        [0.0; 4],
    ) {
        out.push((Kind::Lanterns, shape));
    }
}

/// An airship crossing over the sea, her cabin lit by night.
fn airship(
    age: f32,
    length: f32,
    t: f32,
    lamps: f32,
    dice: &mut Dice,
    eye: &Eye,
    out: &mut Vec<(Kind, Shape)>,
) {
    let z = dice.range(430.0, 560.0);
    let way = dice.sign();
    let size = 170.0;
    let x = crossing(reach(z) + size * 0.55, way, age / length);
    let y = z * dice.range(0.24, 0.34) + 2.0 * (t * 0.21).sin();
    let Some((level, k)) = eye.see([x, y, z]) else {
        return;
    };
    if let Some(shape) = eye.shape(
        level,
        [size * 0.55 * k, size * 0.18 * k],
        [level[0], level[1], k, eye.haze(z) * 0.7],
        [way, lamps, size, t % 1000.0],
        [0.0; 4],
    ) {
        out.push((Kind::Airship, shape));
    }
}

/// A rocket climbing off the horizon and away downrange, its trail lit
/// behind it, and high up its exhaust spreading wide.
fn rocket(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let bearing = dice.range(-0.3, -0.12) * dice.sign();
    let Some(base) = eye.toward(bearing, 0.0) else {
        return;
    };
    let Some((middle, half)) = above(-0.3, eye) else {
        return;
    };
    // Slowly off the pad, then faster.
    let u = age / (length - 12.0);
    let up = 1.25 * u.min(1.3).powf(1.7);
    let lean = -bearing.signum() * dice.range(0.28, 0.4);
    let gone = smooth(length, length - 9.0, age);
    // No wider than its trail, its light and their glow reach, and no higher.
    const GLOW: f32 = 0.4;
    let head = base[0] + lean * up * up;
    let (left, right) = (base[0].min(head) - GLOW, base[0].max(head) + GLOW);
    let top = (middle[1] + half[1]).min(base[1] + up + GLOW);
    let low = middle[1] - half[1];
    let (left, right) = (left.max(-half[0]), right.min(half[0]));
    if left >= right {
        return;
    }
    if let Some(shape) = eye.shape(
        [(left + right) * 0.5, (top + low) * 0.5],
        [(right - left) * 0.5, (top - low) * 0.5],
        [base[0], base[1], up, lean],
        [age, gone, dice.range(0.0, 100.0), 0.0],
        [0.0; 4],
    ) {
        out.push((Kind::Rocket, shape));
    }
}

/// What of the glass a lighthouse's beam lights on the sea: its `foot` its
/// bearing and how far under the horizon, the beam pointing `side` to the
/// right and `toward` the ship. The middle and half the size on the level
/// glass, as `beam_on_sea` in the shader has it.
fn swept(foot: [f32; 2], side: f32, toward: f32, eye: &Eye) -> Option<([f32; 2], [f32; 2])> {
    let down = 0.75 * toward + 0.02;
    let long = side.hypot(down);
    let way = [side / long, down / long];
    let mut low = [f32::MAX; 2];
    let mut high = [f32::MIN; 2];
    for k in 0..=12 {
        let along = k as f32 * 0.07;
        let wide = 1.8 * (0.010 + 0.17 * along);
        for across in [-wide, wide] {
            let right = along * way[0] + across * way[1];
            let under = along * way[1] - across * way[0];
            let at = (foot[1] + under).clamp(0.0, 0.7);
            let bearing = (foot[0] + right).clamp(-0.8, 0.8);
            if let Some(on) = eye.toward(bearing, -at) {
                for i in 0..2 {
                    low[i] = low[i].min(on[i].clamp(-1.1, 1.1));
                    high[i] = high[i].max(on[i].clamp(-1.1, 1.1));
                }
            }
        }
    }
    let half = [0.5 * (high[0] - low[0]), 0.5 * (high[1] - low[1])];
    (half[0] > 0.0 && half[1] > 0.0)
        .then_some(([0.5 * (low[0] + high[0]), 0.5 * (low[1] + high[1])], half))
}

/// A lighthouse on a rock, the seas breaking on it, its two beams going
/// round through the rain.
fn lighthouse(
    age: f32,
    length: f32,
    t: f32,
    wave: f32,
    dice: &mut Dice,
    eye: &Eye,
    out: &mut Vec<(Kind, Shape)>,
) {
    // Drawn as one this much further off and larger, which looks the same.
    const NEAR: f32 = 1.5;
    let z = dice.range(190.0, 240.0) / NEAR;
    let shown = smooth(0.0, 8.0, age) * smooth(length, length - 8.0, age);
    // The ship sails past it, no further off to a side than it has faded by.
    let x = passed(age, length).clamp(-reach(z) * 1.6, reach(z) * 1.6);
    let Some((level, k)) = eye.see([x, -EYE, z]) else {
        return;
    };
    let k = k / NEAR;
    let turn = (t as f64 / 9.0).rem_euclid(1.0) as f32 * std::f32::consts::TAU;
    let a = [level[0], level[1], k, 0.0];
    // How much the beams point across the view, and how much one blinds,
    // coming round to the eye.
    let blind = turn.cos().abs().powi(40);
    // How far above and below the lamp its light reaches, in metres: further
    // as a beam comes round.
    let tall = 25.0 + 19.0 * blind.sqrt();
    // How much the beam to the right comes this way; the other as much goes.
    let comes = turn.cos() * turn.sin().signum();
    let c = [turn.sin().abs().max(0.02), blind, tall, comes];
    let b = [turn, shown, t % 1000.0, dice.range(0.0, 100.0)];
    // The beams, as wide as the glass, round the lamp.
    let lamp = level[1] + 46.5 * k;
    if let Some(shape) = eye.shape([0.0, lamp], [1.12, tall * k], a, b, c) {
        out.push((Kind::Sweep, shape));
    }
    // The beam that comes this way on the water, and there alone.
    let toward = turn.cos().abs();
    let side = turn.sin() * turn.cos().signum();
    let foot = [x.atan2(z), EYE / x.hypot(z)];
    // A wave over the glass hides that sea.
    let lit = shown * smooth(-0.35, -1.1, wave);
    if let (true, Some((middle, half))) = (lit > 0.0, swept(foot, side, toward, eye)) {
        let a = [foot[0], foot[1], side, toward];
        let b = [lit, 0.0, 0.0, 0.0];
        if let Some(shape) = eye.shape(middle, half, a, b, [0.0; 4]) {
            out.push((Kind::Swept, shape));
        }
    }
    // Its rock, a little of the sea and what bursts over it; and above that
    // only the tower: metres from the rock, and half the size.
    for ([x, y], half) in [([-3.0, 5.0], [44.0, 27.0]), ([-4.0, 43.0], [6.0, 11.0])] {
        let middle = [level[0] + x * k, level[1] + y * k];
        if let Some(shape) = eye.shape(middle, [half[0] * k, half[1] * k], a, b, c) {
            out.push((Kind::Lighthouse, shape));
        }
    }
}

/// The kraken: its arms up out of the sea one after another, writhing, and
/// under again.
fn kraken(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let z0 = dice.range(48.0, 62.0);
    // It holds on to the ship, and falls back slowly.
    let x0 = dice.range(-0.12, 0.12) * z0 + 0.25 * passed(age, length);
    let mut arms: Vec<_> = (0..6)
        .map(|i| {
            let side = (i as f32 - 2.5) / 2.5;
            (
                x0 + side * 19.0 + dice.range(-2.0, 2.0),
                z0 + dice.range(-9.0, 12.0),
                dice.range(13.0, 24.0) * (1.15 - 0.35 * side.abs()),
                if side < 0.0 { 1.0 } else { -1.0 },
                dice.range(0.0, 4.0),
                dice.range(0.0, 100.0),
            )
        })
        .collect();
    // The farthest first.
    arms.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (x, z, tall, curl, late, seed) in arms {
        let since = age - late;
        let up = smooth(0.0, 5.0, since) * smooth(length, length - 5.0, age + late * 0.5);
        if up <= 0.0 {
            continue;
        }
        let Some((level, k)) = eye.see([x, -EYE, z]) else {
            continue;
        };
        if let Some(shape) = eye.shape(
            [level[0], level[1] + tall * 0.5 * k],
            [tall * 0.62 * k, tall * 0.62 * k],
            eye.anchor(level, k, z),
            [tall, up, age, seed],
            [curl, 0.0, 0.0, 0.0],
        ) {
            out.push((Kind::Arm, shape));
        }
    }
}

/// A fireball: a great meteor low across the sky, breaking up, lighting the
/// sea under it, its trail glowing after it has gone.
fn fireball(age: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let way = dice.sign();
    let (Some(from), Some(to), Some((middle, half)), Some(horizon)) = (
        eye.toward(-0.5 * way, dice.range(0.5, 0.58)),
        eye.toward(0.34 * way, dice.range(0.14, 0.22)),
        above(-0.5, eye),
        eye.toward(0.0, 0.0),
    ) else {
        return;
    };
    let since = age - 0.5;
    if since < 0.0 {
        return;
    }
    let path = [to[0] - from[0], to[1] - from[1]];
    // How far along it is; brightening, flaring twice, and out.
    let g = (since / 3.4).min(1.0);
    let flares = |at: f32| (-((g - at) / 0.05).powi(2)).exp();
    let flare = smooth(0.0, 0.25, g)
        * smooth(1.0, 0.94, g)
        * (0.75 + 1.6 * flares(0.62) + 2.4 * flares(0.87));
    if let Some(shape) = eye.shape(
        middle,
        half,
        [from[0], from[1], to[0], to[1]],
        [since, 3.4, dice.range(0.0, 100.0), horizon[1]],
        [from[0] + path[0] * g, from[1] + path[1] * g, g, flare],
    ) {
        out.extend(strips(shape).map(|s| (Kind::Fireball, s)));
    }
    // Pieces breaking off it, falling behind and below, glowing out.
    for i in 0..9 {
        let off = 0.5 + 0.05 * i as f32;
        let slower = dice.range(0.35, 0.8);
        let aside = dice.range(-0.03, 0.03);
        let since = since - off * 3.4;
        if !(0.0..2.6).contains(&since) {
            continue;
        }
        let place = |since: f32| {
            let u = off + since / 3.4 * slower;
            [
                from[0] + path[0] * u,
                from[1] + path[1] * u - 0.03 * since * since + aside * since,
            ]
        };
        let width = eye.pixel * 1.4;
        let look = [width, 1.6 * (-since * 1.3).exp(), 0.0];
        let tail = place((since - 0.25).max(0.0));
        streak(
            place(since),
            tail,
            width * 4.0,
            look,
            [1.0, 0.66, 0.34],
            eye,
            out,
        );
    }
}

/// 3 to 6 gulls keeping up with the ship, hanging on the wind off the side,
/// wandering up and down it, flapping to climb and gliding down, dropping
/// to the water now and then. They come up from astern and fall back there.
fn gulls(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let n = 3 + (dice.next() * 4.0) as usize;
    for _ in 0..n {
        let centre = [
            dice.range(-9.0, 9.0),
            dice.range(0.10, 0.42),
            dice.range(14.0, 32.0),
        ];
        // Well up in the sky, the further off the higher.
        let centre = [centre[0], centre[1] * centre[2], centre[2]];
        let pace = dice.range(0.24, 0.42);
        let [p, q, r] = [(); 3].map(|()| dice.range(0.0, std::f32::consts::TAU));
        let late = dice.range(0.0, 3.0);
        let path = |age: f32| {
            let a = age * pace;
            let astern =
                1.0 - smooth(late, late + 8.0, age) * smooth(length, length - 9.0, age + late);
            // Dropping towards the horizon now and then.
            let drop = (age * 0.11 + q).sin().max(0.0).powi(10) * centre[1];
            [
                centre[0] + 5.5 * (a + p).sin() + 2.5 * (a * 2.3 + q).sin()
                    - astern * (reach(centre[2]) + 32.0),
                centre[1] + 1.6 * (a * 1.6 + r).sin() + 0.7 * (a * 3.7 + p).sin() - drop,
                centre[2] + 4.5 * (a * 0.8 + r).sin() + 2.0 * (a * 1.9 + p).sin(),
            ]
        };
        let climb = (path(age + 0.4)[1] - path(age - 0.2)[1]) / 0.6;
        let effort = smooth(-0.5, 1.3, climb + 0.8 * (age * 0.43 + r).sin());
        let wings = Wings {
            species: 0.0,
            half: 0.65,
            beat: [age * 16.0 + p, 0.05 + 0.6 * effort],
            held: [0.20, -0.10],
            fold: 0.0,
        };
        fly(&path, age, 7.0, wings, eye, out);
    }
}

/// A school of flying fish breaking the surface one after another, gliding
/// 20 to 50 metres in skimming arcs, rings spreading where they touch.
fn flying_fish(age: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let n = 5 + (dice.next() * 4.0) as usize;
    let way = dice.sign();
    let z = dice.range(12.0, 28.0);
    let x0 = dice.range(-0.3, 0.3) * z;
    for i in 0..n {
        let launch = i as f32 * 1.4 + dice.range(0.0, 1.0);
        let flight = dice.range(1.8, 3.2);
        let speed = dice.range(13.0, 17.0);
        let lane = [x0 + dice.range(-6.0, 6.0), z + dice.range(-8.0, 8.0)];
        let since = age - launch;
        let start = [lane[0] - way * speed * flight * 0.5, lane[1]];
        let end = [lane[0] + way * speed * flight * 0.5, lane[1]];
        // Rings where it broke the surface and where it came down.
        for (point, at) in [(start, launch), (end, launch + flight)] {
            let ring = age - at;
            if (0.0..2.5).contains(&ring) {
                let point = [point[0] - WAY * ring, point[1]];
                splash(point, ring, [1.2, 0.8, 0.0], eye.haze(point[1]), eye, out);
            }
        }
        if !(0.0..flight).contains(&since) {
            continue;
        }
        let u = since / flight;
        // Two arcs, a skim between them.
        let arc = if u < 0.6 { u / 0.6 } else { (u - 0.6) / 0.4 };
        let height = if u < 0.6 { 1.1 } else { 0.5 } * (std::f32::consts::PI * arc).sin();
        let rising = if u < 0.6 { 1.1 / 0.6 } else { 0.5 / 0.4 }
            * (std::f32::consts::PI * arc).cos()
            * std::f32::consts::PI
            / flight;
        let at = [start[0] + way * speed * since, -EYE + 0.1 + height, lane[1]];
        let Some((level, k)) = eye.see(at) else {
            continue;
        };
        let heading = (rising / speed).atan();
        let (s, c) = heading.sin_cos();
        if let Some(shape) = eye.shape(
            level,
            [0.25 * k + eye.pixel, 0.25 * k + eye.pixel],
            eye.anchor(level, k, at[2]),
            [c * way, s * way, 0.4, 0.9],
            [0.0; 4],
        ) {
            out.push((Kind::Fish, shape));
        }
    }
}

/// Which ship: a barque, a steamer or a trawler, and her length.
fn ship_kind(dice: &mut Dice) -> (usize, f32) {
    let kind = (dice.next() * 3.0) as usize;
    (kind, [45.0, 80.0, 24.0][kind])
}

/// A ship crossing the view a kilometre or so off, her lamps lit at night.
fn ship(
    age: f32,
    length: f32,
    t: f32,
    lamps: f32,
    dice: &mut Dice,
    eye: &Eye,
    out: &mut Vec<(Kind, Shape)>,
) {
    let (kind, size) = ship_kind(dice);
    let way = dice.sign();
    let z = dice.range(350.0, 800.0) * if kind == 2 { 0.6 } else { 1.0 };
    let across = z * 0.75;
    let x = crossing(across, way, age / length);
    let Some((level, k)) = eye.see([x, -EYE, z]) else {
        return;
    };
    let wide = size * if kind == 1 { 1.7 } else { 0.6 };
    if let Some(shape) = eye.shape(
        level,
        [wide * k, size * 0.8 * k],
        eye.anchor(level, k, z),
        [way, lamps, size, t % 1000.0],
        [kind as f32, 0.0, 0.0, 0.0],
    ) {
        out.push((Kind::Ship, shape));
    }
}

/// A storm far off at night: flashes lighting the clouds over the
/// horizon, a bolt to the sea now and then.
fn lightning(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let bearing = dice.range(-0.45, 0.45);
    let flashes = 6 + (dice.next() * 5.0) as usize;
    for i in 0..flashes {
        let at = dice.range(1.0, length - 1.0);
        let bolt = dice.next() < 0.5;
        let seed = dice.next() * 100.0;
        let since = age - at;
        if !(0.0..0.6).contains(&since) {
            continue;
        }
        let flash = (-since * 7.0).exp() * (1.0 + 0.5 * (since * 50.0 + i as f32).sin());
        let strike = if bolt { (-since * 12.0).exp() } else { 0.0 };
        let b = bearing + dice.range(-0.04, 0.04);
        let (Some(base), Some(top)) = (eye.toward(b, 0.0), eye.toward(b + 0.01, 0.06)) else {
            continue;
        };
        let spread = ((top[0] - base[0]).powi(2) + (top[1] - base[1]).powi(2)).sqrt();
        // Round the glow over the top of the bolt, out to where it fades.
        if let Some(shape) = eye.shape(
            top,
            [spread * 4.2, spread * 1.6],
            [base[0], base[1], top[0], top[1]],
            [seed, flash * 0.5, strike, eye.pixel * 0.8],
            [0.0; 4],
        ) {
            out.push((Kind::Bolt, shape));
        }
    }
}

/// Meteors every few seconds, now and then a fireball with a green trail.
fn shooting_stars(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let mut at = dice.range(0.0, 3.0);
    while at < length {
        let fireball = dice.next() < 0.15;
        let lasts = if fireball { 2.2 } else { dice.range(0.5, 1.1) };
        let from = [dice.range(-0.5, 0.5), dice.range(0.3, 0.75)];
        let way = [dice.range(-0.4, 0.4), -dice.range(0.15, 0.35)];
        let since = age - at;
        let next = at + dice.range(3.0, 9.0);
        if (0.0..lasts).contains(&since) {
            let head = [from[0] + way[0] * since, from[1] + way[1] * since];
            let trail = if fireball { 0.7 } else { 0.3 };
            let back = (since - trail).max(0.0);
            let tail = [from[0] + way[0] * back, from[1] + way[1] * back];
            if let (Some(h), Some(tl)) =
                (eye.toward(head[0], head[1]), eye.toward(tail[0], tail[1]))
            {
                let fade = smooth(lasts * 0.6, lasts, since);
                let (width, bright, colour) = if fireball {
                    (eye.pixel * 2.5, 4.0, [0.7, 1.0, 0.75])
                } else {
                    (eye.pixel * 1.4, 2.5, [0.95, 0.95, 1.0])
                };
                streak(
                    h,
                    tl,
                    eye.pixel * 6.0,
                    [width, bright, fade],
                    colour,
                    eye,
                    out,
                );
            }
        }
        at = next;
    }
}

/// Fish darting through the glowing wake, every few seconds, each a green
/// streak of light through the water under the glass.
fn glowing_wake(age: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let mut at = dice.range(0.0, 2.0);
    while at < age + 1.0 {
        let range = dice.range(6.0, 14.0);
        let x = dice.range(-0.4, 0.4) * range;
        let dart = [dice.range(-3.0, 3.0), dice.range(-1.0, 1.0)];
        let since = age - at;
        let next = at + dice.range(1.5, 4.5);
        if (0.0..0.8).contains(&since) {
            let head = [x + dart[0] * since, -EYE, range + dart[1] * since];
            let tail = [
                x + dart[0] * (since - 0.4).max(0.0),
                -EYE,
                range + dart[1] * (since - 0.4).max(0.0),
            ];
            if let (Some((h, k)), Some((tl, _))) = (eye.see(head), eye.see(tail)) {
                let width = 0.06 * k + eye.pixel;
                let look = [width, 0.6, smooth(0.4, 0.8, since)];
                streak(h, tl, width * 4.0, look, [0.15, 0.9, 0.6], eye, out);
            }
        }
        at = next;
    }
}

/// A turtle off the side: its shell awash, swimming slowly across, its
/// head lifting to breathe now and then, rings spreading round it.
fn turtle(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let way = dice.sign();
    let z = dice.range(12.0, 20.0);
    let x =
        dice.range(-0.1, 0.1) * reach(z) + passed(age, length) + way * 0.4 * (age - 0.5 * length);
    let size = dice.range(1.3, 1.8);
    // It comes up for most of the time, and dives again at the end.
    let up = smooth(0.5, 2.5, age) * smooth(length - 0.5, length - 2.5, age);
    let breathe = (age * 0.5).sin().max(0.0).powi(4);
    if up < 0.05 {
        return;
    }
    Body {
        length: size,
        way,
        dark: 0.75,
        fin: 0.0,
        deep: 0.12 - 0.11 * up - 0.03 * breathe,
    }
    .back([x, z], 0.5, 0.08, 0.0, eye, out);
    let ring = (age * 0.6) % 3.0;
    if up > 0.5 {
        splash([x, z], ring, [size * 0.6, 0.5, 0.0], eye.haze(z), eye, out);
    }
}

/// A shark's fin cutting along beside the ship, now ahead, now behind, a
/// ripple at its foot, the body under the water.
fn shark_fin(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let z = dice.range(12.0, 22.0);
    let centre = dice.range(-0.15, 0.15) * reach(z);
    let across = dice.range(3.0, 6.0);
    let period = dice.range(22.0, 30.0);
    let a = age / period * std::f32::consts::TAU;
    let x = centre + across * a.sin();
    // Sinking at its start and end.
    let up = smooth(0.0, 4.0, age) * smooth(length, length - 4.0, age);
    if up < 0.05 {
        return;
    }
    Body {
        length: 3.0,
        // It keeps up with the ship, falling back and coming on again.
        way: 1.0,
        dark: 0.9,
        fin: 0.16 * up,
        deep: 0.15,
    }
    .back([x, z + 2.5 * a.cos()], 0.5, 0.0, 0.0, eye, out);
    if up > 0.3 {
        splash(
            [x, z + 2.5 * a.cos()],
            (age * 0.8) % 1.8,
            [0.7, 0.4 * up, 0.0],
            eye.haze(z),
            eye,
            out,
        );
    }
}

/// A pod of orcas passing, surfacing together: their tall fins and black
/// backs rolling through, a low bushy blow each time.
fn orcas(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let n = 3 + (dice.next() * 3.0) as usize;
    let way = dice.sign();
    let z = dice.range(45.0, 90.0);
    let across = reach(z) * 1.3;
    // Overtaking the ship, or meeting it and soon gone by.
    let x0 = if way > 0.0 {
        crossing(across, way, age / length)
    } else {
        across - (WAY + 3.0) * age
    };
    let rise = dice.range(7.0, 10.0);
    for i in 0..n {
        let bull = i == 0;
        let size = if bull { 7.5 } else { dice.range(5.0, 6.2) };
        let lane = [dice.range(-10.0, 10.0), z + dice.range(-8.0, 8.0)];
        let lag = dice.range(0.0, 1.5);
        let into = (age + lag) % rise;
        let roll = into / 3.2;
        let at = [x0 + lane[0], lane[1]];
        if (0.0..1.0).contains(&roll) {
            Body {
                length: size,
                way,
                dark: 1.0,
                // A bull's fin stands as high as a man.
                fin: if bull { 0.24 } else { 0.12 },
                deep: 0.05,
            }
            .back(at, roll, 0.09, 0.0, eye, out);
        }
        if (0.0..2.5).contains(&into) {
            splash(
                [at[0] + way * size * 0.25, at[1]],
                into,
                [2.2, 0.7, 2.0],
                eye.haze(at[1]),
                eye,
                out,
            );
        }
    }
}

/// Puffins whirring past over the horizon in a string, their stubby wings
/// a blur.
fn puffins(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let n = 3 + (dice.next() * 6.0) as usize;
    let way = dice.sign();
    let z = dice.range(8.0, 14.0);
    for i in 0..n {
        let lag = i as f32 * dice.range(0.6, 1.4);
        let lane = [z + dice.range(-2.0, 3.0), dice.range(4.2, 7.2)];
        let speed = dice.range(9.0, 12.0);
        // Each crosses the whole view in a few seconds, the string spread
        // over the sight's length.
        let start = lag + dice.range(0.0, length - 10.0);
        let since = age - start;
        let span = reach(lane[0]) * 1.4;
        let phase = dice.range(0.0, std::f32::consts::TAU);
        if since < 0.0 || speed * since > 2.0 * span {
            continue;
        }
        let path = |since: f32| {
            [
                way * (speed * since - span),
                -EYE + lane[1] + 0.35 * (since * 1.7 + phase).sin(),
                lane[0] + 0.8 * (since * 1.1 + phase).sin(),
            ]
        };
        let wings = Wings {
            species: 4.0,
            half: 0.3,
            beat: [since * 40.0 + phase, 0.75],
            held: [0.1, 0.0],
            fold: 0.0,
        };
        fly(&path, since, 0.0, wings, eye, out);
    }
}

/// Storm petrels fluttering against the sky close by, darting and
/// dropping to patter on the water, hardly ever still.
fn storm_petrels(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let n = 2 + (dice.next() * 4.0) as usize;
    for _ in 0..n {
        let z = dice.range(10.0, 22.0);
        let centre = dice.range(-0.4, 0.4) * reach(z);
        let wander = dice.range(3.0, 6.0);
        let pace = dice.range(0.5, 0.8);
        let phase = dice.range(0.0, std::f32::consts::TAU);
        let patter = |age: f32| (age * 0.8 + phase).sin().max(0.0).powi(6);
        let path = |age: f32| {
            let a = age * pace + phase;
            // Away off the side until they come, and as they go.
            let enter = smooth(0.0, 4.0, age) * smooth(length, length - 4.0, age);
            let side = if age < length * 0.5 { -1.0 } else { 1.0 };
            let away = (1.0 - enter) * reach(z) * 1.5 * side;
            [
                centre + wander * a.sin() + 1.1 * (age * 1.9 + phase).sin() + away,
                -EYE + 0.4 + 5.2 * (1.0 - patter(age)) + 0.25 * (age * 2.6 + phase).sin(),
                z + 2.5 * (a * 1.3).cos() + 0.7 * (age * 1.6 + phase).cos(),
            ]
        };
        let glide = smooth(0.5, 0.9, (age * 0.9 + 2.0 * phase).sin());
        let wings = Wings {
            species: 3.0,
            half: 0.22,
            beat: [age * 27.0 + phase, 0.75 - 0.65 * glide],
            // Held up over it as it patters.
            held: [0.12 + 0.5 * patter(age), 0.05],
            fold: 0.0,
        };
        fly(&path, age, 3.0, wings, eye, out);
    }
}

/// A satellite crossing the stars: a steady point gliding over in a
/// minute, fading out as it goes into the earth's shadow.
fn satellite(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let from = [dice.range(-0.7, 0.7), dice.range(0.15, 0.4)];
    let to = [-from[0] + dice.range(-0.3, 0.3), dice.range(0.5, 0.85)];
    let shadow = dice.range(0.7, 1.0);
    let u = age / length;
    let lerp = |u: f32| {
        [
            from[0] + (to[0] - from[0]) * u,
            from[1] + (to[1] - from[1]) * u,
        ]
    };
    let (head, tail) = (lerp(u), lerp((u - 0.004).max(0.0)));
    let (Some(h), Some(tl)) = (eye.toward(head[0], head[1]), eye.toward(tail[0], tail[1])) else {
        return;
    };
    let fade = smooth(shadow - 0.15, shadow, u).max(smooth(0.06, 0.0, u));
    streak(
        h,
        tl,
        eye.pixel * 4.0,
        [eye.pixel * 1.3, 1.6, fade],
        [1.0, 0.97, 0.9],
        eye,
        out,
    );
}

/// A meteor shower: a shooting star every second or two, all flying out
/// from one point of the sky, the radiant, now and then a fireball.
fn meteor_shower(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let radiant = [dice.range(-0.4, 0.4), dice.range(0.55, 0.85)];
    let mut at = dice.range(0.0, 1.0);
    while at < length {
        let fireball = dice.next() < 0.08;
        let lasts = if fireball { 2.0 } else { dice.range(0.35, 0.9) };
        let angle = dice.range(0.0, std::f32::consts::TAU);
        let (s, c) = angle.sin_cos();
        // Starting a way out from the radiant, flying straight away from it.
        let out_from = dice.range(0.06, 0.35);
        let speed = dice.range(0.3, 0.55);
        let since = age - at;
        let next = at + dice.range(0.6, 2.4);
        if (0.0..lasts).contains(&since) {
            let point = |r: f32| [radiant[0] + c * r, radiant[1] + s * r * 0.8];
            let head = point(out_from + speed * since);
            let trail = if fireball { 0.6 } else { 0.25 };
            let tail = point(out_from + speed * (since - trail).max(0.0));
            if let (Some(h), Some(tl)) =
                (eye.toward(head[0], head[1]), eye.toward(tail[0], tail[1]))
            {
                let fade = smooth(lasts * 0.5, lasts, since);
                let (width, bright, colour) = if fireball {
                    (eye.pixel * 2.4, 4.0, [1.0, 0.85, 0.6])
                } else {
                    (eye.pixel * 1.3, 2.2, [0.92, 0.95, 1.0])
                };
                streak(
                    h,
                    tl,
                    eye.pixel * 6.0,
                    [width, bright, fade],
                    colour,
                    eye,
                    out,
                );
            }
        }
        at = next;
    }
}

/// A fishing fleet working on the horizon at night: a line of trawlers
/// a few miles off, hardly moving, their lamps strung across the dark.
fn fishing_fleet(
    age: f32,
    length: f32,
    t: f32,
    lamps: f32,
    dice: &mut Dice,
    eye: &Eye,
    out: &mut Vec<(Kind, Shape)>,
) {
    let n = 4 + (dice.next() * 4.0) as usize;
    let drift = dice.sign() * 0.6;
    let z = dice.range(1800.0, 2600.0);
    let centre = dice.range(-0.25, 0.25) * reach(z);
    for _ in 0..n {
        let at = [
            centre + dice.range(-0.7, 0.7) * reach(z) + drift * (age - length * 0.5),
            z + dice.range(-600.0, 600.0),
        ];
        let way = dice.sign();
        let Some((level, k)) = eye.see([at[0], -EYE, at[1]]) else {
            continue;
        };
        if let Some(shape) = eye.shape(
            level,
            [
                24.0 * 0.6 * k + eye.pixel * 4.0,
                24.0 * 0.8 * k + eye.pixel * 4.0,
            ],
            eye.anchor(level, k, at[1]),
            [way, lamps, 24.0, t % 1000.0],
            [2.0, 0.0, 0.0, 0.0],
        ) {
            out.push((Kind::Ship, shape));
        }
    }
}

/// How a bird holds its wings: its species, as `species` in the shader
/// takes it; half its span, metres; where in its beat it is, radians, and
/// how far they go, radians; how far up its arms and its hands are held; how
/// far they are folded back, 0 to 1.
struct Wings {
    species: f32,
    half: f32,
    beat: [f32; 2],
    held: [f32; 2],
    fold: f32,
}

/// A bird along `path` (metres from the eye, by seconds), now at `now`. It
/// heads the way it goes through the air, which goes by the ship at
/// `along` metres a second, noses up and down with its climb, and leans
/// into its turns as far as they take.
fn fly(
    path: &dyn Fn(f32) -> [f32; 3],
    now: f32,
    along: f32,
    wings: Wings,
    eye: &Eye,
    out: &mut Vec<(Kind, Shape)>,
) {
    const STEP: f32 = 0.12;
    let [before, mut at, after] = [now - STEP, now, now + STEP].map(path);
    let [x, y, z] = [0, 1, 2].map(|i| (after[i] - before[i]) / (2.0 * STEP));
    let x = x + along;
    let level = x.hypot(z).max(1e-3);
    let heading = z.atan2(x);
    let climb = y.atan2(level);
    let turn = [0, 2].map(|i| (after[i] - 2.0 * at[i] + before[i]) / (STEP * STEP));
    let bank = (1.4 * (turn[1] * x - turn[0] * z) / level / 9.8).atan();
    // The hands a little behind the arms, and drawn in on the way up; the
    // body rising as the wings press down.
    let [beat, far] = wings.beat;
    let arm = wings.held[0] + far * beat.sin();
    let hand = wings.held[1] + far * 1.35 * (beat - 0.9).sin();
    let fold = (wings.fold + 0.35 * far * beat.cos().max(0.0)).min(1.0);
    at[1] -= 0.14 * wings.half * far * beat.sin();
    let Some((level, k)) = eye.see(at) else {
        return;
    };
    let range = at[0].hypot(at[2]);
    if let Some(shape) = eye.shape(
        level,
        [wings.half * 1.2 * k; 2],
        eye.anchor(level, k, range),
        [heading, climb, bank, wings.half],
        [arm, hand, fold, wings.species],
    ) {
        out.push((Kind::Bird, shape));
    }
}

/// A streak of light from `head` back to `tail` (on the level glass),
/// reaching `spare` either side, of `[width, brightness, fade]` and
/// `colour`.
fn streak(
    head: [f32; 2],
    tail: [f32; 2],
    spare: f32,
    look: [f32; 3],
    colour: [f32; 3],
    eye: &Eye,
    out: &mut Vec<(Kind, Shape)>,
) {
    let middle = [(head[0] + tail[0]) * 0.5, (head[1] + tail[1]) * 0.5];
    let half = [
        (head[0] - tail[0]).abs() * 0.5 + spare,
        (head[1] - tail[1]).abs() * 0.5 + spare,
    ];
    if let Some(shape) = eye.shape(
        middle,
        half,
        [head[0], head[1], tail[0], tail[1]],
        [look[0], look[1], look[2], 0.0],
        [colour[0], colour[1], colour[2], 0.0],
    ) {
        out.push((Kind::Streak, shape));
    }
}

/// How far across a sight crossing `across` metres either side of
/// straight out has come, going `way`, `u` of the way through.
fn crossing(across: f32, way: f32, u: f32) -> f32 {
    way * across * (2.0 * u - 1.0)
}

/// How far off straight out what lies still in the water is, `age` seconds
/// into a sight of `length`: the ship sails past it, abeam halfway.
fn passed(age: f32, length: f32) -> f32 {
    -WAY * (age - 0.5 * length)
}

/// How far either side of straight out the glass sees at `range` metres.
fn reach(range: f32) -> f32 {
    range * LENS
}

/// An animal whose back breaks the surface: its length, which way it
/// swims (+1 to the right), how dark it is, its fin's height and how deep
/// it swims, for its length.
struct Body {
    length: f32,
    way: f32,
    dark: f32,
    fin: f32,
    deep: f32,
}

impl Body {
    /// Its back breaking the surface at `at` (metres, on the sea),
    /// `progress` along its arc (0 its head just out, 1 its tail just in),
    /// the arc rising `arch` of its length, its flukes lifted `flukes`.
    fn back(
        &self,
        at: [f32; 2],
        progress: f32,
        arch: f32,
        flukes: f32,
        eye: &Eye,
        out: &mut Vec<(Kind, Shape)>,
    ) {
        let Some((level, k)) = eye.see([at[0], -EYE, at[1]]) else {
            return;
        };
        let wide = self.length * 1.8;
        let tall = self.length * (arch + self.fin + 0.5 * flukes) + 0.3;
        if let Some(shape) = eye.shape(
            level,
            [wide * k, tall * k],
            eye.anchor(level, k, at[1]),
            [self.length, progress, arch, flukes],
            [self.way, self.dark, self.fin, self.deep],
        ) {
            out.push((Kind::Back, shape));
        }
    }
}

/// Water thrown up at `at` (metres, on the sea), `since` seconds ago:
/// `[size, strength, mode]`, `size` metres, of the `mode` (0 rings, 1
/// spray, 2 a blow), under `haze`.
fn splash(
    at: [f32; 2],
    since: f32,
    [size, strength, mode]: [f32; 3],
    haze: f32,
    eye: &Eye,
    out: &mut Vec<(Kind, Shape)>,
) {
    let Some((level, k)) = eye.see([at[0], -EYE, at[1]]) else {
        return;
    };
    let flat = EYE / at[1];
    // Rings spread flat on the sea; spray and a blow rise from it.
    let half = if mode > 0.5 {
        [size * 1.4, size * 1.3]
    } else {
        [size * 2.6, size * 2.6 * flat]
    };
    if let Some(shape) = eye.shape(
        level,
        [half[0] * k, half[1] * k + eye.pixel],
        [level[0], level[1], k, haze],
        [since, size, strength, mode],
        [flat, at[0], 0.0, 0.0],
    ) {
        out.push((Kind::Splash, shape));
    }
}

/// A pod of dolphins crossing, leaping clear one after another, spray
/// where they go back in.
fn dolphins(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let n = 3 + (dice.next() * 4.0) as usize;
    let z = dice.range(25.0, 55.0);
    let across = reach(z) * 1.2;
    for _ in 0..n {
        let lane = [dice.range(-8.0, 8.0), z + dice.range(-6.0, 6.0)];
        let period = dice.range(2.4, 3.4);
        let phase = dice.range(0.0, period);
        let size = dice.range(2.0, 2.6);
        let x = lane[0] + crossing(across, 1.0, age / length);
        let airborne = 1.1;
        let into = (age + phase) % period;
        if into < airborne {
            Body {
                length: size,
                // Racing the ship.
                way: 1.0,
                dark: 0.65,
                fin: 0.14,
                deep: 0.0,
            }
            .back([x, lane[1]], into / airborne, 0.4, 0.0, eye, out);
        }
        let since = into - airborne;
        if (0.0..1.0).contains(&since) {
            splash(
                [x + size * 0.9, lane[1]],
                since,
                [1.0, 0.7, 1.0],
                eye.haze(lane[1]),
                eye,
                out,
            );
        }
    }
}

/// A whale off the beam: it blows, rolls its back through, blows again,
/// and sounds, its flukes raised.
fn whale(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let z = dice.range(70.0, 150.0);
    let x0 = dice.range(-0.1, 0.6) * reach(z);
    let size = dice.range(12.0, 16.0);
    // Going the ship's way, a little slower.
    let x = x0 - 0.35 * WAY * age;
    let body = Body {
        length: size,
        way: 1.0,
        dark: 0.85,
        fin: 0.035,
        deep: 0.06,
    };
    let sounds = length - 12.0;
    let mut at = 3.0;
    while at < sounds - 6.0 {
        let since = age - at;
        if (0.0..5.0).contains(&since) {
            splash(
                [x + size * 0.3, z],
                since,
                [6.0, 1.0, 2.0],
                eye.haze(z),
                eye,
                out,
            );
        }
        let roll = (since - 0.3) / 6.0;
        if (0.0..1.0).contains(&roll) {
            body.back([x, z], roll, 0.07, 0.0, eye, out);
        }
        at += dice.range(13.0, 17.0);
    }
    // Sounding: a higher arch, the flukes lifting clear as it goes.
    let roll = (age - sounds) / 9.0;
    if (0.0..1.0).contains(&roll) {
        let flukes = smooth(0.45, 0.75, roll) * smooth(1.0, 0.9, roll);
        body.back([x, z], roll, 0.12, flukes, eye, out);
    }
}

/// An albatross gliding on stiff wings, up into the wind and down again to
/// the wave tops in wide curves, leaning hard into each, hardly ever a beat.
fn albatross(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let way = dice.sign();
    let z = dice.range(34.0, 54.0);
    let across = reach(z) * 1.5;
    let swoop = dice.range(0.5, 0.65);
    let path = |age: f32| {
        let a = age * swoop;
        [
            crossing(across, way, age / length) + 3.0 * (2.0 * a).sin(),
            -EYE + 3.4 + 12.5 * (0.5 + 0.5 * a.sin()).powf(1.1),
            z + 13.0 * (a + 0.5).cos(),
        ]
    };
    // A beat or two, now and then, low down.
    let effort = smooth(0.93, 1.0, (age * 0.31).sin());
    let wings = Wings {
        species: 1.0,
        half: 1.6,
        beat: [age * 7.0, 0.012 + 0.3 * effort],
        held: [0.09, -0.07],
        fold: 0.0,
    };
    fly(&path, age, 7.0 * way, wings, eye, out);
}

/// Gannets wheeling high over a shoal, folding one by one into a dart and
/// plunging, spray thrown up where each goes in.
fn gannets(age: f32, length: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let n = 3 + (dice.next() * 4.0) as usize;
    let centre = [dice.range(-0.4, 0.4), dice.range(26.0, 42.0)];
    let centre = [centre[0] * reach(centre[1]), centre[1]];
    for _ in 0..n {
        let radius = dice.range(7.0, 14.0);
        let height = dice.range(12.0, 22.0);
        let pace = dice.range(0.45, 0.65) * dice.sign();
        let phase = dice.range(0.0, std::f32::consts::TAU);
        let dives = dice.range(5.0, length - 4.0);
        let fall = 1.2;
        let path = |age: f32| {
            // Going over into its dive, it soon stops wheeling.
            let since = (age - dives).max(0.0);
            let a = (age.min(dives) + 0.3 * (1.0 - (-since / 0.3).exp())) * pace + phase;
            let wide = radius * (1.0 + 0.2 * (a * 0.37 + phase).sin());
            let up = height + 1.1 * (age.min(dives) * 0.5 + phase).sin();
            [
                centre[0] + wide * a.cos(),
                -EYE + up * (1.0 - (since / fall).powi(2)),
                centre[1] + wide * 0.8 * a.sin(),
            ]
        };
        let since = age - dives;
        if since > fall {
            if since < fall + 1.6 {
                let [x, _, z] = path(dives + fall);
                splash(
                    [x - WAY * (since - fall), z],
                    since - fall,
                    [1.6, 1.0, 1.0],
                    eye.haze(z),
                    eye,
                    out,
                );
            }
            continue;
        }
        let fold = smooth(0.0, 0.45, since);
        let effort = smooth(-0.3, 0.5, (age * 0.55 + phase).sin()) * (1.0 - fold);
        let wings = Wings {
            species: 2.0,
            half: 0.9,
            beat: [age * 14.0 + phase, 0.03 + 0.5 * effort],
            held: [0.12 * (1.0 - fold), -0.05],
            fold,
        };
        fly(&path, age, 0.0, wings, eye, out);
    }
}

/// A halo round the sun, sun dogs at its sides, while the sun is low
/// enough for them to be on the glass.
fn sun_dogs(shown: f32, sun: [f32; 3], eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    if !(0.0..0.45).contains(&sun[1]) {
        return;
    }
    // Round the halo, 22° off and a little more for the dogs' tails: its
    // corners on the glass, a ring round the sun; none below the horizon.
    let across = 1.0 / (sun[0] * sun[0] + sun[2] * sun[2]).sqrt();
    let right = [sun[2] * across, 0.0, -sun[0] * across];
    let up = [
        sun[1] * right[2] - sun[2] * right[1],
        sun[2] * right[0] - sun[0] * right[2],
        sun[0] * right[1] - sun[1] * right[0],
    ];
    let mut low = [f32::MAX; 2];
    let mut high = [f32::MIN; 2];
    for i in 0..12 {
        let (s, c) = (i as f32 * std::f32::consts::TAU / 12.0).sin_cos();
        let (s, c) = (s * 0.5, c * 0.5);
        let d = [
            sun[0] + c * right[0] + s * up[0],
            sun[1] + c * right[1] + s * up[1],
            sun[2] + c * right[2] + s * up[2],
        ];
        if let Some((level, _)) = eye.see(scale3(d, 1e3)) {
            low = [low[0].min(level[0]), low[1].min(level[1])];
            high = [high[0].max(level[0]), high[1].max(level[1])];
        }
    }
    let Some(horizon) = eye.toward(0.0, -0.01) else {
        return;
    };
    low[1] = low[1].max(horizon[1]);
    if low[0] > high[0] || low[1] > high[1] {
        return;
    }
    let middle = [(low[0] + high[0]) * 0.5, (low[1] + high[1]) * 0.5];
    let half = [(high[0] - low[0]) * 0.5, (high[1] - low[1]) * 0.5];
    if let Some(shape) = eye.shape(
        middle,
        half,
        [sun[0], sun[1], sun[2], shown],
        [0.0; 4],
        [0.0; 4],
    ) {
        out.push((Kind::Halo, shape));
    }
}

/// A floe drifting by close aboard with seals or penguins on it, one
/// sliding off into the sea as it passes.
fn floe(age: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let penguins = if dice.next() < 0.5 { 0.0 } else { 1.0 };
    let z = dice.range(22.0, 40.0);
    let half = dice.range(4.0, 7.0);
    let seed = dice.range(0.0, 100.0);
    let across = reach(z) + half;
    // Drifting aft as the ship sails on, from the bow to the quarter.
    let x = across - WAY * age;
    let slides = dice.range(0.3, 0.6) * 2.0 * across / WAY;
    let slide = ((age - slides) / 3.0).clamp(-1.0, 1.0);
    let Some((level, k)) = eye.see([x, -EYE, z]) else {
        return;
    };
    if let Some(shape) = eye.shape(
        level,
        [(half + 1.5) * k, 1.5 * k],
        eye.anchor(level, k, z),
        [half, penguins, slide, seed],
        [0.0; 4],
    ) {
        out.push((Kind::Floe, shape));
    }
    let since = (age - slides) / 3.0 - 0.85;
    if since > 0.0 {
        splash(
            [x + half + 0.8, z],
            since * 3.0,
            [0.8, 0.8, 1.0],
            eye.haze(z),
            eye,
            out,
        );
    }
}

/// A whale hurling itself clear, turning in the air and crashing back on
/// its side, twice.
fn breach(age: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let way = dice.sign();
    let z = dice.range(90.0, 180.0);
    let x = dice.range(-0.4, 0.5) * reach(z) - WAY * (age - 8.0);
    let size = dice.range(11.0, 14.0);
    let flight = 3.2;
    let body = Body {
        length: size,
        way,
        dark: 0.8,
        fin: 0.02,
        deep: 0.0,
    };
    for at in [3.0, 3.0 + dice.range(8.0, 12.0)] {
        let since = age - at;
        if (0.0..flight).contains(&since) {
            body.back([x, z], since / flight, 0.6, 0.0, eye, out);
        }
        // Water streaming off as it comes out; its head goes back in about
        // two thirds through.
        if (0.0..2.5).contains(&since) {
            splash(
                [x - way * size * 0.8, z],
                since,
                [6.0, 0.8, 1.0],
                eye.haze(z),
                eye,
                out,
            );
        }
        let crash = since - flight * 0.6;
        if (0.0..5.0).contains(&crash) {
            splash(
                [x + way * size * 0.8, z],
                crash,
                [9.0, 1.0, 1.0],
                eye.haze(z),
                eye,
                out,
            );
        }
    }
}

/// A waterspout lowering from the squall's cloud base a few kilometres
/// off, touching down, drifting, and lifting away again.
fn waterspout(
    age: f32,
    length: f32,
    t: f32,
    dice: &mut Dice,
    eye: &Eye,
    out: &mut Vec<(Kind, Shape)>,
) {
    let z = dice.range(800.0, 1500.0);
    let x = dice.range(-0.5, 0.5) * reach(z) + age * dice.range(-4.0, 4.0);
    let height = dice.range(400.0, 600.0);
    let seed = dice.range(0.0, 100.0);
    let lowered = smooth(2.0, 18.0, age).min(smooth(length - 2.0, length - 14.0, age));
    let (Some((foot, k)), Some((middle, _))) =
        (eye.see([x, -EYE, z]), eye.see([x, height * 0.5, z]))
    else {
        return;
    };
    if let Some(shape) = eye.shape(
        middle,
        [height * 0.25 * k, height * 0.55 * k],
        [foot[0], foot[1], k, eye.haze(z) * 0.5],
        [height, lowered, t % 1000.0, seed],
        [0.0; 4],
    ) {
        out.push((Kind::Spout, shape));
    }
}

/// The green flash, for the second the sun's last (or first) sliver
/// shows over the sea.
fn green_flash(sun: [f32; 3], eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    // (Flattened as the shader has it, `sun_disc`.)
    let radius = sun_radius(0.0, sun[1].asin());
    let top = sun[1].asin() + radius / 1.14;
    let strength = smooth(-0.002, 0.0, top) * smooth(0.008, 0.003, top);
    if strength <= 0.0 {
        return;
    }
    let Some((level, _)) = eye.see(scale3(sun, 1e3)) else {
        return;
    };
    let half = radius * 3.0 / LENS;
    if let Some(shape) = eye.shape(
        level,
        [half, half],
        [0.0; 4],
        [strength, 0.0, 0.0, 0.0],
        [0.0; 4],
    ) {
        out.push((Kind::Flash, shape));
    }
}

/// How far off the landmarks on the horizon stand, metres.
const HORIZON: f32 = 3000.0;

/// A slab falling from one of the icebergs on the horizon: a white burst
/// rising from its foot, drifting and thinning.
fn calving(
    age: f32,
    dice: &mut Dice,
    scenery: &[[f32; 4]],
    eye: &Eye,
    out: &mut Vec<(Kind, Shape)>,
) {
    let bergs: Vec<&[f32; 4]> = scenery
        .iter()
        .filter(|s| (0.5..2.0).contains(&s[3]))
        .collect();
    if bergs.is_empty() {
        return;
    }
    let [bearing, half, height, _] =
        *bergs[(dice.next() * bergs.len() as f32) as usize % bergs.len()];
    // At one end, so the burst rises against the sky.
    let side = bearing + half * if dice.next() < 0.5 { -0.85 } else { 0.85 };
    let at = [side.sin() * HORIZON, side.cos() * HORIZON];
    let size = height * HORIZON;
    // Through the haze the landmarks are drawn through.
    let haze = eye.haze(HORIZON).min(0.2);
    let since = age - 2.0;
    if (0.0..10.0).contains(&since) {
        splash(at, since, [size, 1.0, 2.0], haze, eye, out);
    }
}

/// A corked bottle drifting by close aboard, bobbing on the chop.
fn bottle(age: f32, length: f32, t: f32, dice: &mut Dice, eye: &Eye, out: &mut Vec<(Kind, Shape)>) {
    let z = dice.range(12.0, 20.0);
    let x = passed(age, length);
    let seed = dice.range(0.0, 100.0);
    let Some((level, k)) = eye.see([x, -EYE, z]) else {
        return;
    };
    let tilt = 0.25 * (t * 1.1 + seed).sin() - 0.1;
    let bob = 0.03 * (t * 1.7 + seed).sin();
    if let Some(shape) = eye.shape(
        level,
        [0.35 * k, 0.25 * k],
        eye.anchor(level, k, z),
        [tilt.cos(), tilt.sin(), bob, seed],
        [0.0; 4],
    ) {
        out.push((Kind::Bottle, shape));
    }
}

/// What draws each coast ahead, in [`Coast`]'s order.
pub const COASTS: [&str; 17] = [
    "fs_cliffs",
    "fs_port",
    "fs_mountains",
    "fs_islands",
    "fs_lowland",
    "fs_fjord",
    "fs_glacier",
    "fs_stacks",
    "fs_palms",
    "fs_desert",
    "fs_village",
    "fs_turbines",
    "fs_castle",
    "fs_peaks",
    "fs_volcanic",
    "fs_karst",
    "fs_mesas",
];

/// The coasts that may lie along the horizon (`coast` in the shader).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coast {
    Cliffs,
    Port,
    Mountains,
    Islands,
    Lowland,
    Fjord,
    Glacier,
    Stacks,
    Palms,
    Desert,
    Village,
    Turbines,
    Castle,
    /// These are seen in the round, over a map of heights (`terrain`).
    Peaks,
    Volcanic,
    Karst,
    Mesas,
}

impl Coast {
    /// Over how many rounds of the heavens it is drawn again ([`crate::lens::Drawing::part`]):
    /// rock and ice only follow the light, what blinks or turns must keep up.
    pub fn parts(self) -> u32 {
        match self {
            Self::Mountains
            | Self::Fjord
            | Self::Glacier
            | Self::Stacks
            | Self::Village
            | Self::Castle
            | Self::Peaks
            | Self::Volcanic
            | Self::Karst
            | Self::Mesas => 4,
            Self::Cliffs | Self::Port => 2,
            _ => 1,
        }
    }

    pub const ALL: [Self; 17] = [
        Self::Cliffs,
        Self::Port,
        Self::Mountains,
        Self::Islands,
        Self::Lowland,
        Self::Fjord,
        Self::Glacier,
        Self::Stacks,
        Self::Palms,
        Self::Desert,
        Self::Village,
        Self::Turbines,
        Self::Castle,
        Self::Peaks,
        Self::Volcanic,
        Self::Karst,
        Self::Mesas,
    ];
    /// Those of the open, mostly warm, seas: all but the ice.
    const USUAL: [Self; 15] = [
        Self::Cliffs,
        Self::Port,
        Self::Mountains,
        Self::Islands,
        Self::Lowland,
        Self::Stacks,
        Self::Palms,
        Self::Desert,
        Self::Village,
        Self::Turbines,
        Self::Castle,
        Self::Peaks,
        Self::Volcanic,
        Self::Karst,
        Self::Mesas,
    ];

    /// What the logbook calls it.
    pub fn words(self) -> &'static str {
        match self {
            Self::Cliffs => "White cliffs in sight",
            Self::Port => "A port city in sight",
            Self::Mountains => "Mountains over the horizon",
            Self::Islands => "Passing islands",
            Self::Lowland => "A low coast in sight",
            Self::Fjord => "A fjord opening ahead",
            Self::Glacier => "A glacier's front in sight",
            Self::Stacks => "Sea stacks off a headland",
            Self::Palms => "A palm beach in sight",
            Self::Desert => "A desert shore, dunes behind it",
            Self::Village => "An old town on its hill",
            Self::Turbines => "A wind farm out at sea",
            Self::Castle => "A castle on its headland",
            Self::Peaks => "Snow peaks over the horizon",
            Self::Volcanic => "A volcanic island in sight",
            Self::Karst => "Limestone towers in sight",
            Self::Mesas => "Red tablelands in sight",
        }
    }

    /// Half its width, radians, and its height, the sine of elevation: from
    /// the least to the most.
    fn size(self) -> [f32; 4] {
        match self {
            Self::Cliffs => [0.3, 0.6, 0.05, 0.072],
            Self::Port => [0.28, 0.42, 0.075, 0.105],
            Self::Mountains => [0.6, 0.95, 0.085, 0.13],
            Self::Islands => [0.55, 0.9, 0.04, 0.06],
            Self::Lowland => [0.4, 0.75, 0.04, 0.055],
            Self::Fjord => [0.6, 0.95, 0.09, 0.13],
            Self::Glacier => [0.55, 0.9, 0.05, 0.065],
            Self::Stacks => [0.35, 0.5, 0.06, 0.085],
            Self::Palms => [0.35, 0.65, 0.036, 0.048],
            Self::Desert => [0.6, 0.95, 0.045, 0.062],
            Self::Village => [0.28, 0.42, 0.065, 0.09],
            Self::Turbines => [0.5, 0.85, 0.06, 0.08],
            Self::Castle => [0.3, 0.45, 0.07, 0.095],
            Self::Peaks => [0.6, 0.95, 0.1, 0.145],
            Self::Volcanic => [0.34, 0.5, 0.085, 0.12],
            Self::Karst => [0.45, 0.8, 0.065, 0.09],
            Self::Mesas => [0.55, 0.9, 0.05, 0.072],
        }
    }
}

/// Whether `sight` stands where a coast would.
pub fn on_the_horizon(sight: Sight) -> bool {
    matches!(
        sight,
        Sight::Volcano | Sight::Fireworks | Sight::Lighthouse | Sight::IceTower
    )
}

/// The coast on the horizon of stop `stop` under `condition`, if there is one:
/// most stops are out of sight of land, and all in thick weather, or with
/// something on the horizon already; as `showings` has it, which may name one.
pub fn coast_of(
    seed: u64,
    stop: i64,
    condition: Condition,
    planned: &[Planned],
    showings: &Showings,
) -> Option<Coast> {
    match showings.land() {
        Land::Saved => {}
        Land::Open => return None,
        Land::Coast(coast) => return Some(coast),
    }
    let mut dice = Dice::new(seed ^ (stop as u64).wrapping_mul(0x9e6c_63d0_876a_3f6b));
    let (chance, kinds): (f32, &[Coast]) = match condition {
        Condition::CalmDawn | Condition::TradeWinds | Condition::MoonlitNight => {
            (0.35, &Coast::USUAL)
        }
        Condition::Doldrums => (
            0.45,
            &[
                Coast::Palms,
                Coast::Desert,
                Coast::Islands,
                Coast::Village,
                Coast::Volcanic,
                Coast::Karst,
                Coast::Mesas,
            ],
        ),
        // Then there always is land: an island (`landmark`), or this.
        Condition::Landfall => (0.7, &Coast::USUAL),
        Condition::HighLatitude => (
            0.45,
            &[Coast::Mountains, Coast::Fjord, Coast::Glacier, Coast::Peaks],
        ),
        Condition::StarryNight => (
            0.25,
            &[
                Coast::Port,
                Coast::Lowland,
                Coast::Islands,
                Coast::Village,
                Coast::Castle,
                Coast::Volcanic,
                Coast::Peaks,
            ],
        ),
        Condition::Thunderhead => (
            0.3,
            &[
                Coast::Islands,
                Coast::Lowland,
                Coast::Cliffs,
                Coast::Stacks,
                Coast::Palms,
                Coast::Volcanic,
                Coast::Karst,
            ],
        ),
        _ => return None,
    };
    let taken = planned.iter().any(|p| on_the_horizon(p.sight));
    let there = dice.next() < showings.coasts().chance(chance) && !taken;
    there.then(|| kinds[(dice.next() * kinds.len() as f32) as usize % kinds.len()])
}

/// It as `eye` sees it `into` the stop, sliding by as the ship sails on.
pub fn coast(
    coast: Coast,
    seed: u64,
    stop: i64,
    into: f32,
    snow: bool,
    eye: &Eye,
    look: &Look,
) -> Option<Shape> {
    let mut dice = Dice::new(seed ^ (stop as u64).wrapping_mul(0xd1b5_4a32_d192_ed03));
    let [narrow, wide, low, high] = coast.size();
    let half = dice.range(narrow, wide);
    let height = dice.range(low, high);
    let halfway = dice.range(-0.3, 0.3);
    let bearing = halfway - (into - 0.5 * HOLD as f32) * SLIDES + look.slid;
    // Up to its top; its image, which fades, less far down.
    // (Mountains fill the width, so no higher than they are.)
    let (above, below) = match coast {
        Coast::Mountains | Coast::Fjord | Coast::Peaks => (1.08, 0.45),
        _ => (1.3, 0.75),
    };
    // What of it is ever in view: 30° either side, and as far as it drifts.
    let width = (2.0 * half).min(1.2);
    let spare = half - 0.5 * width;
    let stretch = (-halfway).clamp(-spare, spare);
    let top = eye.toward(bearing, height * above)?;
    let foot = eye.toward(bearing, -height * below)?;
    // What of it is on the glass, or a little past.
    let end = |at: f32| {
        let on = eye.toward(at.clamp(-0.8, 0.8), 0.0);
        on.map_or(1.2 * at.signum(), |p| p[0].clamp(-1.2, 1.2))
    };
    let (left, right) = (end(bearing - half), end(bearing + half));
    let spare = eye.pixel * 2.0;
    eye.shape(
        [0.5 * (left + right), 0.5 * (top[1] + foot[1])],
        [
            0.5 * (right - left).abs() + spare,
            0.5 * (top[1] - foot[1]).abs() + spare,
        ],
        [bearing, half, height, height * above],
        [
            dice.next(),
            // Never quite lost in it.
            0.75 * eye.haze(dice.range(6_000.0, 10_000.0)),
            (look.clock % 1000.0) as f32,
            if snow { 1.0 } else { 0.0 },
        ],
        // Out of the haze as it comes, and into it as it goes.
        [look.settled, below, stretch, width],
    )
}

/// A landmark on the horizon (`thing`: bearing, half its width, height as
/// the sine of elevation, kind), number `i`.
pub fn landmark(thing: [f32; 4], i: usize, eye: &Eye) -> Option<Shape> {
    let [bearing, half, height, _] = thing;
    let middle = eye.toward(bearing, 0.0)?;
    let top = eye.toward(bearing, height * 1.2)?;
    // The glass spreads bearings unevenly, so the wider of its two ends.
    let mut wide = 0.0f32;
    for end in [bearing - half, bearing + half] {
        let side = eye.toward(end, 0.0)?;
        wide = wide.max((side[0] - middle[0]).abs().max((side[1] - middle[1]).abs()));
    }
    let tall = (top[1] - middle[1]).abs() + eye.pixel * 3.0;
    eye.shape(
        middle,
        [wide + eye.pixel * 2.0, tall],
        thing,
        [i as f32, 0.0, 0.0, 0.0],
        [0.0; 4],
    )
}

/// The band of the glass the shapes `drawn` of `shapes` are in: its middle and
/// half its height, field units, less than nothing when there are none. The
/// frame reads their layer only there. Shapes of many quads place those past
/// their own area, so theirs is all of it.
pub fn band(shapes: &[Shape; SHAPES], drawn: &[(usize, std::ops::Range<u32>)]) -> [f32; 2] {
    let (mut low, mut high) = (f32::MAX, f32::MIN);
    for (kind, range) in drawn {
        // (The soft ones are in a layer of their own first.)
        if SOFT.contains(kind) {
            continue;
        }
        // What a volcano throws up keeps to its own.
        let bombs = *kind == Kind::Bombs as usize;
        if !bombs && (range.start >= MANY || !matches!(KINDS[*kind].0, "vs_sight" | "vs_bird")) {
            return [0.0, 2.0];
        }
        let range = if bombs {
            range.start / MANY..range.start / MANY + 1
        } else {
            range.clone()
        };
        for shape in &shapes[range.start as usize..range.end as usize] {
            low = low.min(shape.area[1]);
            high = high.max(shape.area[3]);
        }
    }
    if low > high {
        return [0.0, -1.0];
    }
    [(low + high) * 0.5, (high - low) * 0.5]
}

/// What [`sorted`] gives: the shapes, each kind's and the range of them it
/// draws, and the rectangle of the glass the soft ones are laid over the sky in,
/// empty for none.
pub type Sorted = (
    [Shape; SHAPES],
    Vec<(usize, std::ops::Range<u32>)>,
    [f32; 4],
);

/// How high the layer may be, besides all of the glass ([`rows`]).
pub const HEIGHTS: [u32; 3] = [270, 540, 810];

/// The first of the frame's rows the layer has for shapes in `band`, and how
/// many, the fewest of [`HEIGHTS`] that will do, a little to spare about them.
pub fn rows(band: [f32; 2]) -> [u32; 2] {
    let size = crate::lens::SIZE;
    let [middle, half] = band;
    if half < 0.0 {
        return [0, HEIGHTS[0]];
    }
    let row = |p: f32| (0.5 - 0.5 * p.clamp(-1.0, 1.0)) * size as f32;
    let first = (row(middle + half) as u32).saturating_sub(2);
    let last = (row(middle - half) as u32 + 3).min(size);
    let rows = HEIGHTS.into_iter().find(|&h| h >= last - first);
    let rows = rows.unwrap_or(size);
    [first.min(size - rows), rows]
}

/// The first of `shapes`, up to [`SHAPES`] with the one that lays the soft
/// ones ([`SOFT`]), (the scenery, then each sight in the
/// order planned, so a sight is never cut for a later one), in their kinds'
/// order, and the range of them each kind draws. With `horizon`, the lowest and
/// the highest it is on the glass, the soft ones over it are not laid in the
/// layer but over the sky (`fs_soft`), in the last rectangle, so the layer need
/// be no higher for them.
pub fn sorted(mut shapes: Vec<(Kind, Shape)>, horizon: Option<[f32; 2]>) -> Sorted {
    shapes.truncate(SHAPES - 1);
    let soft = shapes
        .iter()
        .filter(|(kind, _)| SOFT.contains(&(*kind as usize)))
        .map(|(_, shape)| shape.area)
        .reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        });
    let mut above = [0.0; 4];
    if let Some(mut area) = soft {
        // All of it, or what is under the horizon, the sine of the elevation
        // up to which it is laid.
        let mut upto = 2.0;
        if let Some([lowest, highest]) = horizon {
            above = [area[0], area[1].max(lowest), area[2], area[3]];
            area[3] = area[3].min(highest);
            upto = 0.0;
        }
        if area[1] < area[3] {
            let over = Shape {
                area,
                a: [upto, 0.0, 0.0, 0.0],
                ..Shape::default()
            };
            shapes.push((Kind::Soft, over));
        }
    }
    shapes.sort_by_key(|(kind, _)| *kind);
    let mut out = [Shape::default(); SHAPES];
    let mut ranges: Vec<(usize, std::ops::Range<u32>)> = Vec::new();
    for (i, (kind, shape)) in shapes.into_iter().enumerate() {
        out[i] = shape;
        let i = i as u32;
        if kind.quads() > 1 {
            ranges.push((kind as usize, i * MANY..i * MANY + kind.quads()));
            continue;
        }
        match ranges.last_mut() {
            Some((k, range)) if *k == kind as usize => range.end = i + 1,
            _ => ranges.push((kind as usize, i..i + 1)),
        }
    }
    (out, ranges, above)
}

/// A forced sight for the previews and the benchmark: its name, the
/// condition and parts of the day of a stop it suits, the kind of shape that
/// shows it, from how far into the stop to look for that, and how long after
/// it shows to take the frame.
pub struct Preview {
    pub name: &'static str,
    pub sight: Sight,
    pub condition: Condition,
    pub when: u8,
    pub kind: Option<Kind>,
    pub from: f64,
    pub after: f64,
}

pub const PREVIEWS: [Preview; 42] = {
    use Condition::*;
    use Kind as K;
    use Sight as S;
    const DAY: u8 = MORNING | MIDDAY | super::AFTERNOON;
    #[rustfmt::skip]
    const fn p(name: &'static str, sight: Sight, condition: Condition, when: u8, kind: Kind, from: f64, after: f64) -> Preview {
        Preview { name, sight, condition, when, kind: Some(kind), from, after }
    }
    #[rustfmt::skip]
    const fn at(name: &'static str, sight: Sight, condition: Condition, when: u8, from: f64) -> Preview {
        Preview { name, sight, condition, when, kind: None, from, after: 0.0 }
    }
    #[rustfmt::skip]
    let previews = [
        p("gulls", S::Gulls, TradeWinds, DAY, K::Bird, 30.0, 0.0),
        p("flying-fish", S::FlyingFish, TradeWinds, DAY, K::Fish, 9.0, 0.0),
        p("ship", S::Ship, TradeWinds, DAY, K::Ship, 50.0, 0.0),
        p("ship-night", S::Ship, MoonlitNight, NIGHT, K::Ship, 50.0, 0.0),
        p("lightning", S::Lightning, MoonlitNight, NIGHT, K::Bolt, 8.0, 0.0),
        p("shooting-stars", S::ShootingStars, MoonlitNight, NIGHT, K::Streak, 8.0, 0.0),
        p("glowing-wake", S::GlowingWake, MoonlitNight, NIGHT, K::Streak, 8.0, 0.0),
        p("dolphins", S::Dolphins, TradeWinds, DAY, K::Back, 20.0, 0.5),
        p("whale", S::Whale, HighLatitude, DAY, K::Splash, 9.0, 2.5),
        p("albatross", S::Albatross, Squall, DAY, K::Bird, 10.0, 6.0),
        p("gannets", S::Gannets, TradeWinds, DAY, K::Bird, 20.0, 0.0),
        p("sun-dogs", S::SunDogs, HighLatitude, SUN_LOW, K::Halo, 30.0, 0.0),
        p("floe", S::Floe, HighLatitude, DAY, K::Floe, 40.0, 0.0),
        p("breach", S::Breach, TradeWinds, DAY, K::Back, 5.0, 1.2),
        p("waterspout", S::Waterspout, Squall, DAY, K::Spout, 10.0, 20.0),
        p("green-flash", S::GreenFlash, Landfall, DUSK | DAWN, K::Flash, 0.0, 0.5),
        at("aurora-surge", S::AuroraSurge, HighLatitude, NIGHT, 50.0),
        p("calving", S::Calving, HighLatitude, DAY, K::Splash, 5.0, 1.5),
        p("bottle", S::Bottle, TradeWinds, DAY, K::Bottle, 49.0, 0.0),
        p("turtle", S::Turtle, Doldrums, DAY, K::Back, 48.0, 0.0),
        p("shark-fin", S::SharkFin, Doldrums, DAY, K::Back, 10.0, 5.0),
        p("orcas", S::Orcas, HighLatitude, DAY, K::Back, 9.0, 0.0),
        p("puffins", S::Puffins, HighLatitude, DAY, K::Bird, 5.0, 1.5),
        p("storm-petrels", S::StormPetrels, Gale, DAY, K::Bird, 10.0, 6.0),
        p("satellite", S::Satellite, StarryNight, NIGHT, K::Streak, 20.0, 0.0),
        p("meteor-shower", S::MeteorShower, StarryNight, NIGHT, K::Streak, 20.0, 0.0),
        p("fishing-fleet", S::FishingFleet, StarryNight, NIGHT, K::Ship, 40.0, 0.0),
        p("eclipse", S::Eclipse, TradeWinds, super::AFTERNOON, K::Eclipse, 50.0, 0.0),
        p("eclipse-ending", S::Eclipse, TradeWinds, super::AFTERNOON, K::Eclipse, 63.0, 0.0),
        p("comet", S::Comet, StarryNight, NIGHT, K::Comet, 40.0, 0.0),
        p("volcano", S::Volcano, StarryNight, NIGHT, K::Volcano, 40.0, 0.0),
        p("sunbeams", S::Sunbeams, Thunderstorm, DAY, K::Beams, 50.0, 0.0),
        p("rainbow", S::Rainbow, Thunderstorm, DAY, K::Bow, 50.0, 0.0),
        p("ice-tower", S::IceTower, HighLatitude, DAY, K::Berg, 45.0, 0.0),
        p("flying-dutchman", S::GhostShip, Fog, NIGHT, K::Ghost, 45.0, 0.0),
        p("fireworks", S::Fireworks, StarryNight, NIGHT, K::Burst, 89.0, 0.7),
        p("lanterns", S::Lanterns, StarryNight, NIGHT, K::Lanterns, 45.0, 0.0),
        p("airship", S::Airship, Landfall, DUSK, K::Airship, 45.0, 0.0),
        p("rocket", S::Rocket, StarryNight, NIGHT, K::Rocket, 62.0, 0.0),
        p("lighthouse", S::Lighthouse, Gale, NIGHT, K::Lighthouse, 47.0, 0.0),
        p("kraken", S::Kraken, Thunderstorm, super::AFTERNOON | DUSK, K::Arm, 40.0, 0.0),
        p("fireball", S::Fireball, StarryNight, NIGHT, K::Fireball, 6.0, 2.6),
    ];
    previews
};

#[cfg(test)]
mod tests {
    use super::super::{middle_of, sun_at};
    use super::*;

    #[test]
    fn every_stop_has_its_sights_between_the_mists() {
        for stop in 0..200 {
            for (condition, part) in [
                (Condition::TradeWinds, MIDDAY),
                (Condition::MoonlitNight, NIGHT),
                (Condition::Landfall, DUSK),
                (Condition::Gale, MORNING),
            ] {
                let planned = plan(3, stop, condition, part, 0.3, &Showings::default());
                for p in &planned {
                    if p.start > 0.0 {
                        assert!(p.start >= MIST_OUT && p.start + p.length <= HOLD as f32 - MIST_IN);
                    }
                }
                let big: Vec<_> = planned.iter().filter(|p| p.sight == Sight::Ship).collect();
                assert!(big.len() <= 1);
            }
        }
    }

    /// The light a lighthouse throws on the sea goes round from the one side to
    /// the other, and its shape on the glass holds it all.
    #[test]
    fn a_lighthouse_lights_the_sea_as_it_turns() {
        let eye = Eye {
            view: [1.0, 0.0, 1.0, 0.0],
            haze: 0.0,
            pixel: 1.0 / 540.0,
        };
        let foot = [0.1, 0.03];
        let mut last = f32::MAX;
        for k in 1..18 {
            let turn = (90.0 - 10.0 * k as f32).to_radians();
            let (side, toward) = (turn.sin(), turn.cos());
            let (middle, half) = swept(foot, side, toward, &eye).unwrap();
            // Further and further to the left.
            assert!(middle[0] < last + 0.02, "{k}");
            last = middle[0];
            // Down the middle of it, all on the shape.
            let long = side.hypot(0.75 * toward + 0.02);
            for along in [0.05, 0.2, 0.35] {
                let under = foot[1] + along * (0.75 * toward + 0.02) / long;
                let on = eye.toward(foot[0] + along * side / long, -under).unwrap();
                for i in 0..2 {
                    assert!((on[i] - middle[i]).abs() < half[i] + 0.03, "{k} {along}");
                }
            }
        }
    }

    /// A rainbow and sunbeams never show together, however much does.
    #[test]
    fn one_light_at_a_time_fills_the_sky() {
        let mut settings = crate::porthole::scene::Pages::default();
        settings.scene.choose(4, 3);
        settings.show(true);
        let showings = settings.drawn().showings;
        let mut seen = 0;
        for stop in 0..400 {
            for condition in [Condition::Squall, Condition::Thunderstorm, Condition::Snow] {
                let plan = plan(7, stop, condition, DAYLIGHT, 0.2, &showings);
                let sky: Vec<_> = plan.iter().filter(|p| fills_the_sky(p.sight)).collect();
                seen += usize::from(sky.len() > 1);
                for (i, a) in sky.iter().enumerate() {
                    for b in &sky[..i] {
                        assert!(a.start >= b.start + b.length || b.start >= a.start + a.length);
                    }
                }
            }
        }
        // They do take turns.
        assert!(seen > 0);
    }

    /// Its bursts come one at a time, some way apart, and no two in a row are
    /// as hard; the clock runs on between them.
    #[test]
    fn the_volcano_bursts_now_and_then() {
        let mut starts: Vec<(f32, f32)> = Vec::new();
        for i in 0..6000 {
            let t = i as f32 * 0.02;
            let (since, hard) = burst(t, 41.7);
            assert!((0.0..12.0).contains(&since) && (0.25..=1.0).contains(&hard));
            if starts
                .last()
                .is_none_or(|(at, _)| (t - since - at).abs() > 0.1)
            {
                starts.push((t - since, hard));
            }
        }
        assert!((14..=18).contains(&starts.len()), "{}", starts.len());
        for two in starts.windows(2) {
            assert!(two[1].0 - two[0].0 > 3.5 && two[1].1 != two[0].1);
        }
    }

    #[test]
    fn strips_leave_out_only_what_is_past_the_rim() {
        let whole = Shape {
            area: [-1.05, -0.5, 1.05, 1.1],
            ..Shape::default()
        };
        let cut: Vec<Shape> = strips(whole).collect();
        for i in 0..=100 {
            for j in 0..=100 {
                let p = [i as f32 * 0.021 - 1.05, j as f32 * 0.015995 - 0.4999];
                let held = cut
                    .iter()
                    .filter(|s| {
                        let [x0, y0, x1, y1] = s.area;
                        (x0..=x1).contains(&p[0]) && (y0..y1).contains(&p[1])
                    })
                    .count();
                let inside = p[0].hypot(p[1]) < 1.05;
                assert!(held <= 1 && (held == 1 || !inside), "{p:?} in {held}");
            }
        }
    }

    #[test]
    fn the_band_holds_every_shape() {
        let at = |low: f32, high: f32| Shape {
            area: [-0.5, low, 0.5, high],
            ..Shape::default()
        };
        let (none, drawn, _) = sorted(Vec::new(), None);
        assert!(band(&none, &drawn)[1] < 0.0);
        let ship = (Kind::Ship, at(-0.1, 0.2));
        let (some, drawn, _) = sorted(vec![ship, (Kind::Bird, at(0.1, 0.6))], None);
        let [middle, half] = band(&some, &drawn);
        assert!((middle - half + 0.1).abs() < 1e-6 && (middle + half - 0.6).abs() < 1e-6);
        let (many, drawn, _) = sorted(vec![(Kind::Burst, at(0.1, 0.2))], None);
        assert_eq!(band(&many, &drawn), [0.0, 2.0]);
        // Smoke over the horizon is laid over the sky, and only the rest in
        // the layer.
        let smoke = vec![ship, (Kind::Ash, at(-0.05, 0.9))];
        let (all, drawn, above) = sorted(smoke.clone(), None);
        assert!(band(&all, &drawn)[1] > 0.45 && above[1] >= above[3]);
        let (few, drawn, above) = sorted(smoke, Some([-0.02, 0.02]));
        assert!(band(&few, &drawn)[1] < 0.2);
        assert_eq!(above, [-0.5, -0.02, 0.5, 0.9]);
    }

    #[test]
    fn the_layer_holds_the_band() {
        let size = crate::lens::SIZE;
        for middle in [-1.0f32, -0.7, 0.0, 0.33, 1.0] {
            for half in [0.0f32, 0.1, 0.24, 0.3, 0.49, 0.7, 2.0] {
                let [first, rows] = rows([middle, half]);
                assert!(HEIGHTS.contains(&rows) || rows == size);
                assert!(first + rows <= size);
                let row = |p: f32| (0.5 - 0.5 * p.clamp(-1.0, 1.0)) * size as f32;
                assert!(first as f32 <= (row(middle + half) - 1.0).max(0.0));
                assert!((first + rows) as f32 >= (row(middle - half) + 1.0).min(size as f32));
            }
        }
        assert_eq!(rows([0.0, -1.0]), [0, HEIGHTS[0]]);
        assert_eq!(rows([0.0, 0.1])[1], HEIGHTS[0]);
    }

    #[test]
    fn every_kind_has_its_shader() {
        assert_eq!(KINDS.len(), Kind::Streak as usize + 1);
        for (kind, entry) in [
            (Kind::Comet, "fs_sight_comet"),
            (Kind::Burst, "fs_sight_burst"),
            (Kind::Bombs, "fs_sight_bomb"),
            (Kind::Coast, "fs_sight_coast"),
            (Kind::Swept, "fs_sight_swept"),
            (Kind::Lighthouse, "fs_sight_lighthouse"),
            (Kind::Arm, "fs_sight_arm"),
            (Kind::Streak, "fs_sight_streak"),
        ] {
            assert_eq!(KINDS[kind as usize].1, entry);
        }
    }

    /// What is set off never shows, what is set often shows more, and the
    /// kraken is a rare sight as it comes.
    #[test]
    fn sights_show_as_often_as_set() {
        let count = |text: &str| {
            let showings: Showings = toml::from_str(text).unwrap();
            let stops = 0..2000;
            let there = stops.filter(|&stop| {
                plan(5, stop, Condition::Gale, MIDDAY, 0.8, &showings)
                    .iter()
                    .any(|p| p.sight == Sight::Kraken)
            });
            there.count()
        };
        let [off, rare, normal, often] =
            ["off", "rare", "normal", "often"].map(|often| count(&format!("kraken = \"{often}\"")));
        assert_eq!(off, 0);
        assert!(rare < normal && normal < often, "{rare} {normal} {often}");
        assert!((15..160).contains(&normal), "{normal} of 2000");
    }

    /// The great iceberg takes most of a stop to sail past, and still comes.
    #[test]
    fn the_great_iceberg_finds_the_time() {
        let there = (0..500).filter(|&stop| {
            plan(
                5,
                stop,
                Condition::HighLatitude,
                MIDDAY,
                0.8,
                &Showings::default(),
            )
            .iter()
            .any(|p| p.sight == Sight::IceTower && p.length >= 78.0)
        });
        let there = there.count();
        assert!(there > 25, "{there} of 500");
    }

    /// A stop has one or two sights as they come, some none, and a scene with
    /// many has more.
    #[test]
    fn sights_leave_the_sea_to_itself_at_times() {
        let count = |showings: &Showings| -> Vec<usize> {
            (0..2000)
                .map(|stop| plan(5, stop, Condition::TradeWinds, MIDDAY, 0.8, showings).len())
                .collect()
        };
        let usual = count(&Showings::default());
        let mean = usual.iter().sum::<usize>() as f32 / 2000.0;
        assert!((1.0..1.8).contains(&mean), "{mean} a stop");
        let none = usual.iter().filter(|&&n| n == 0).count();
        assert!((100..700).contains(&none), "{none} of 2000 with none");
        let mut settings = crate::porthole::scene::Pages::default();
        settings.scene.choose(4, 3);
        settings.show(true);
        let many = count(&settings.drawn().showings);
        assert!(many.iter().sum::<usize>() > usual.iter().sum::<usize>() * 3 / 2);
    }

    #[test]
    fn an_eclipse_only_comes_with_the_sun_in_the_window() {
        let stops = (super::super::DAY / HOLD) as i64;
        let mut some = 0;
        for stop in 0..stops * 200 {
            let part = super::super::part_of_day(middle_of(stop));
            let sun = sun_at(middle_of(stop)).1;
            for p in plan(
                7,
                stop,
                Condition::TradeWinds,
                part,
                sun,
                &Showings::default(),
            ) {
                if p.sight == Sight::Eclipse {
                    assert!(ECLIPSED.contains(&sun_at(middle_of(stop)).1));
                    some += 1;
                }
            }
        }
        assert!(some > 0);
    }

    #[test]
    fn a_bird_heads_climbs_and_leans_as_it_flies() {
        let eye = Eye {
            view: [1.0, 0.0, 1.0, 0.0],
            haze: 1e4,
            pixel: 1.0 / 520.0,
        };
        let flown = |path: &dyn Fn(f32) -> [f32; 3]| {
            let wings = Wings {
                species: 0.0,
                half: 0.6,
                beat: [0.0, 0.0],
                held: [0.0, 0.0],
                fold: 0.0,
            };
            let mut out = Vec::new();
            fly(path, 0.0, 0.0, wings, &eye, &mut out);
            out[0].1.b
        };
        let [heading, climb, bank, _] = flown(&|t| [8.0 * t, 0.0, 30.0]);
        assert!(heading.abs() < 1e-3 && climb.abs() < 1e-3 && bank.abs() < 1e-2);
        let [heading, climb, ..] = flown(&|t| [-8.0 * t, 4.0 * t, 30.0]);
        assert!((heading.abs() - std::f32::consts::PI).abs() < 1e-3 && climb > 0.4);
        // Turning to the left of its way, then to the right, it leans apart.
        let [.., left, _] = flown(&|t| [8.0 * t, 0.0, 30.0 + 2.0 * t * t]);
        let [.., right, _] = flown(&|t| [8.0 * t, 0.0, 30.0 - 2.0 * t * t]);
        assert!(left > 0.3 && right < -0.3);
    }

    #[test]
    fn the_shapes_go_in_kind_order() {
        let shape = Shape::default();
        let (_, ranges, _) = sorted(
            vec![
                (Kind::Bird, shape),
                (Kind::Scenery, shape),
                (Kind::Bird, shape),
            ],
            None,
        );
        assert_eq!(
            ranges,
            vec![(Kind::Scenery as usize, 0..1), (Kind::Bird as usize, 1..3)]
        );
    }
}
