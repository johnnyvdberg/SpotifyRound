//! The porthole: the sea and the sky through a ship's round window, over a
//! voyage.
//!
//! A day lasts half an hour: the sun rises, crosses and sets, and the moon
//! takes the night, moving all the time. The weather changes every
//! [`HOLD`] seconds to a condition that suits the hour (fog in the morning,
//! squalls and gales by day, landfall at sunset, moonlit nights), and the
//! ship rolls to its sea. Only the view out is shown: the round glass, its
//! corners cleared, no cabin round it.
//!
//! The view is one fragment shader (`shaders/lens/porthole.wgsl`) over one
//! uniform block, on the [lens](crate::lens) the observatory and the
//! microscope use. The sky's gradient, the sun and the moon are worked out
//! live each frame, since they move; the clouds, which only drift, are baked
//! into a strip wider than the view once a stop (and again when they have
//! drifted off it) without their light, which is applied live; each
//! condition is drawn by a pipeline of its own.

use anyhow::Result;
use slint::wgpu_30::wgpu;

use crate::gpu::Graphics;
use crate::lens::{Dice, Lens, smooth};
use crate::profiling::Phase;
use crate::solar::Hud;
use crate::visuals::{Barometer, Visual, WeatherRow};

pub use crate::lens::SIZE;

/// The shader, after the shared prelude.
pub const SHADER: &str = concat!(
    include_str!("shaders/lens/prelude.wgsl"),
    include_str!("shaders/lens/porthole.wgsl"),
    include_str!("shaders/lens/porthole_clouds.wgsl"),
    include_str!("shaders/lens/porthole_sights.wgsl")
);

mod passage;
pub mod scene;
pub mod settings;
mod sights;
use passage::Passage;
use settings::{Detail, Hours, HoursBy, Often, Settings, Showings};
use sights::{Coast, Eye, Kind, Look, Planned, Shape, Sight};

/// Seconds in a day.
const DAY: f64 = 1800.0;
/// Seconds the weather holds before it changes.
const HOLD: f64 = 100.0;
/// The glass's radius in pixels: the panel's own.
const FIELD: f32 = SIZE as f32 * 0.5;
/// The tangent of half the field of view across the glass: 30°.
const LENS: f32 = 0.577;
/// The eye's height over the sea, in metres.
const EYE: f32 = 4.0;
/// The ship's speed, in knots, and in metres a second: what everything afloat
/// falls astern by.
const KNOTS: f32 = 5.0;
const WAY: f32 = KNOTS * 0.5144;
/// How fast what stands on the horizon slides by, radians a second: some
/// five kilometres off.
const SLIDES: f32 = WAY / 5_000.0;
/// How many stops ahead the barometer looks for each weather: three days.
const AHEAD: i64 = 54;
/// How many entries the logbook keeps.
const LOGBOOK: usize = 40;
/// The sun's angular radius as drawn (`sun.w` in the shader): larger than
/// life, as the moon is.
const SUN_RADIUS: f32 = 0.02;
/// The baked texture: the cloud strip over 512 rows, the wave tile, the
/// moon's face, the mist's and the rock's tiles below, the Milky Way below them (`BAKE_SIZE` in the
/// shader).
const BAKE: [u32; 2] = [1024, 2304];
/// The first row of each of its two cloud strips, for the even stops' clouds
/// and the odd ones'.
const STRIPS: [u32; 2] = [0, 1280];
/// Where the noise the clouds are made of is baked before they are.
const PUFFS: [u32; 4] = [0, 0, 512, 512];
/// The cloud strip's span in azimuth, radians, wider than the view's 60°
/// so the clouds can drift a while before it is baked again.
const STRIP: f32 = 1.9;
/// The sky drawn ahead (`fs_heavens`), texel for texel the cloud strip's, and
/// how many frames it is drawn over, a slice each.
const HEAVENS: [u32; 2] = [BAKE[0], 512 + COAST_ROWS];
/// Its last rows, which hold the stop's coast (`coast_ahead`), in two bands:
/// as fine as the glass shows it.
const COAST_ROWS: u32 = 320;
const SLICES: u32 = 16;
/// How many columns of a cloud strip are baked a frame, in time for the stop
/// it is for: unseen, behind what hides an arrival or as time rushes by; and
/// while frames are shown that leave little time for it.
const QUICKLY: u32 = 24;
const SLOWLY: u32 = 2;
/// How far the clouds may drift from the strip's middle before it is.
const DRIFT: f32 = 0.38;
/// The sine of the highest elevation the strip holds.
const STRIP_TOP: f32 = 0.72;
/// What a frame may take on the Pi, milliseconds, whatever it shows.
#[cfg(test)]
const BUDGET: f64 = 12.0;
/// One weather turns to the next this long before the change of stop and after
/// it, seconds. What only one of them has (rain, bolts, foam blown in streaks)
/// is gone at the change itself, so the pipelines may change there unseen.
const TURN: f32 = 12.0;
/// How far what stands on the horizon slides off as it does, radians: the ship
/// bears away from one landfall and the next comes into view.
const BEARS_AWAY: f32 = 1.5;
/// The sights keep clear of the change by so much. When the ship arrives
/// somewhere at once (the barometer, a scene, a new visit) something hides the
/// glass ([`Cover`]) while the sky is baked, and is gone so long after.
const MIST_IN: f32 = 4.0;
const MIST_OUT: f32 = 5.0;
/// How long after it arrives all of the glass is hidden: long enough for the
/// bake.
const HIDDEN: f32 = 0.75;
/// Where a wave's line lies clear under the glass and clear over it, field
/// units, however it laps (`under_line`).
const UNDER: f32 = -1.5;
const OVER: f32 = 1.5;
/// Where it first shows, its highest laps at the foot of the glass and what
/// runs off it gone (`fs_wave_film`): under this it is not drawn.
const SHOWS: f32 = -1.4;

/// What hides an arrival: the weather closed in, or
/// a wave over the glass, how rough (0 a slow swell, 1 a sea slamming on it).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Cover {
    Weather,
    Wave(f32),
}

impl Cover {
    /// As suits the weather going and the one coming.
    fn between(going: Condition, coming: Condition) -> Self {
        let any = |of: fn(Condition) -> bool| of(going) || of(coming);
        if any(Condition::gale) {
            Cover::Wave(1.0)
        } else if any(|c| matches!(c, Condition::Fog | Condition::Snow) || c.weather().rain > 0.0) {
            Cover::Weather
        } else {
            Cover::Wave(0.15)
        }
    }

    /// How far it is over the view, 0 to 1, `into` seconds after the arrival.
    fn over(self, into: f32) -> f32 {
        // A sea is off the glass before a swell is.
        let goes = match self {
            Cover::Wave(rough) if rough > 0.5 => 3.8,
            _ => MIST_OUT - 0.1,
        };
        1.0 - smooth(HIDDEN, goes, into)
    }
}

/// A moment of the voyage: the weather of its stop and of those either side.
#[derive(Clone, Copy, Debug)]
struct Near {
    was: Condition,
    now: Condition,
    next: Condition,
    /// Seconds into the stop.
    into: f32,
    /// Whether the ship arrived here at once, not out of the stop before.
    fresh: bool,
}

impl Near {
    fn left(&self) -> f32 {
        HOLD as f32 - self.into
    }

    /// The stop beside this one whose weather shows too, as the one turns to
    /// the other (the last, -1, or the next, 1), and how much of that is over.
    fn turning(&self) -> Option<(i64, f32)> {
        if self.left() < TURN {
            Some((1, 0.5 - 0.5 * self.left() / TURN))
        } else if self.into < TURN && !self.fresh {
            Some((-1, 0.5 + 0.5 * self.into / TURN))
        } else {
            None
        }
    }

    /// How much there is, 0 to 1, of something that only the weathers `has` is
    /// true of have: none of it at a change to or from one without.
    fn keeps(&self, has: impl Fn(Condition) -> bool) -> f32 {
        if !has(self.now) {
            return 0.0;
        }
        let mut much = 1.0f32;
        if !self.fresh && !has(self.was) {
            much = much.min(smooth(0.3, TURN, self.into));
        }
        if !has(self.next) {
            much = much.min(smooth(0.3, TURN, self.left()));
        }
        much
    }

    /// How hard it rains and the slant of the drops ([`blown`]): a squall's rain
    /// comes in a while after its cloud and eases as it passes. Rain is over,
    /// and the glass dry, before a weather without comes.
    fn rain(&self) -> (f32, f32) {
        let of = |condition: Condition, into: f32| {
            let weather = condition.weather();
            let squall = if condition == Condition::Squall {
                smooth(20.0, 40.0, into) * (1.0 - smooth(80.0, 98.0, into))
            } else {
                1.0
            };
            (weather.rain * squall, blown(condition))
        };
        let wet = |c: Condition| c.weather().rain > 0.0;
        if !wet(self.now) {
            return (0.0, blown(self.now));
        }
        let (mut rain, mut slant) = of(self.now, self.into);
        if !self.fresh && !wet(self.was) {
            rain *= smooth(2.0, TURN, self.into);
        }
        if !wet(self.next) {
            rain *= smooth(10.0, 24.0, self.left());
        }
        if let Some((side, over)) = self.turning() {
            let other = if side > 0 { self.next } else { self.was };
            if wet(other) {
                let there = of(other, self.into - side as f32 * HOLD as f32);
                let much = if side > 0 { over } else { 1.0 - over };
                rain += (there.0 - rain) * much;
                slant += (there.1 - slant) * much;
            }
        }
        (rain, slant)
    }

    /// How far what stands on the horizon has slid, radians to the right: in
    /// from the right as the stop begins, off to the left as it ends.
    fn slid(&self) -> f32 {
        let off = |by: f32| (1.0 - by / TURN).clamp(0.0, 1.0).powi(2) * BEARS_AWAY;
        if self.left() < TURN {
            -off(self.left())
        } else if self.fresh {
            0.0
        } else {
            off(self.into)
        }
    }

    /// How much of a stop's own is there, 0 to 1, that would else come and go
    /// at once with it.
    fn settled(&self) -> f32 {
        let comes = if self.fresh {
            1.0
        } else {
            smooth(1.2, 9.0, self.into)
        };
        comes.min(smooth(1.2, 9.0, self.left()))
    }
}

/// The uniform block (`Params` in the shader).
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Params {
    frame: [f32; 4],
    view: [f32; 4],
    optics: [f32; 4],
    sun: [f32; 4],
    sun_light: [f32; 4],
    moon: [f32; 4],
    moon_light: [f32; 4],
    moon_phase: [f32; 4],
    zenith: [f32; 4],
    horizon: [f32; 4],
    glow: [f32; 4],
    water: [f32; 4],
    cloud_shade: [f32; 4],
    cloud_lit: [f32; 4],
    light: [f32; 4],
    strip: [f32; 4],
    bake: [f32; 4],
    bake_seed: [f32; 4],
    cloud_sun: [f32; 4],
    waves: [f32; 4],
    wave_shift: [f32; 4],
    glint: [f32; 4],
    foam: [f32; 4],
    rain: [f32; 4],
    drops: [[f32; 4]; DROPS],
    green: [f32; 4],
    flash: [f32; 4],
    bolts: [[f32; 4]; 2 * BOLTS],
    beacon: [f32; 4],
    scene_look: [f32; 4],
    mist: [f32; 4],
    mist_edge: [f32; 4],
    wave: [f32; 4],
    swell: [[f32; 4]; 6],
    hidden: [[u32; 4]; 21],
    turn: [f32; 4],
    strips: [f32; 4],
    next_sea: [f32; 4],
    heaves: [f32; 4],
    sets: [f32; 4],
    layer: [f32; 4],
    dusk: [f32; 4],
    soft: [f32; 4],
    shapes: [Shape; sights::SHAPES],
}

/// What the gale does `into` seconds into a stop whose dice are `dice`:
/// green water over the glass now and then, and lightning.
struct Gale {
    /// Green water's line, field units (below the glass when there is
    /// none), and how long it has been over.
    green: (f32, f32),
    /// The bolts in the sky, how brightly the first lights the sea, and the
    /// flash's light on the clouds.
    bolts: [Bolt; BOLTS],
    flash: f32,
}

/// Bolts in the sky at once, at most.
const BOLTS: usize = 4;

/// A bolt of lightning; the shader (`vs_bolt`) makes its jags and branches.
#[derive(Clone, Copy, Debug, Default)]
struct Bolt {
    /// Where it leaves the cloud and where it ends, in the sea or for one
    /// crawling along the cloud's base in the air: bearing, sine of elevation.
    top: [f32; 2],
    foot: [f32; 2],
    seed: f32,
    /// How bright it is, 0 for none, and its branches, which only the first
    /// of its strokes goes down.
    bright: f32,
    branches: f32,
}

impl Bolt {
    /// Another of a strike's, `age` seconds into it. One in a storm of them
    /// may crawl along the cloud.
    fn strike(dice: &mut Dice, age: f32, crawls: bool) -> Self {
        // It flickers two or three times in a third of a second.
        let pulses = [0.0, dice.range(0.06, 0.12), dice.range(0.18, 0.3)];
        let shown = pulses.map(|p| {
            if age >= p {
                (-(age - p) / 0.075).exp()
            } else {
                0.0
            }
        });
        let bearing = dice.range(-0.55, 0.55);
        let (from, side) = (dice.range(0.20, 0.40), dice.sign());
        let crawls = dice.next() < 0.3 && crawls;
        let foot = if crawls {
            let across = dice.range(0.35, 0.7);
            [bearing - side * across, from + dice.range(-0.10, 0.06)]
        } else {
            [bearing + side * dice.range(0.0, 0.12), 0.0]
        };
        Self {
            top: [bearing, from],
            foot,
            seed: (dice.next() * 97.0).floor(),
            bright: shown.into_iter().fold(0.0, f32::max),
            branches: shown[0].max(0.55 * (-age / 0.22).exp()),
        }
    }
}

impl Gale {
    fn none() -> Self {
        Gale {
            green: (-2.0, 0.0),
            bolts: [Bolt::default(); BOLTS],
            flash: 0.0,
        }
    }

    /// `into` a stop; `seas` and `lightning` are how often those come, the
    /// latter in a storm that is all lightning if it is `wild`.
    fn at(into: f32, dice: &Dice, seas: Often, lightning: Often, wild: bool) -> Self {
        // Green water every half-minute or so: the line climbs up the glass
        // in under a second, holds, and drains away.
        let mut green = (-2.0, 0.0);
        let mut waves = dice.clone();
        let apart = seas.apart();
        let mut t = (waves.range(8.0, 20.0) * apart).max(MIST_OUT + 1.0);
        while t < HOLD as f32 {
            let peak = waves.range(-0.2, 1.4);
            let age = into - t;
            if (0.0..3.8).contains(&age) {
                let level = UNDER + (peak - UNDER) * smooth(0.0, 0.7, age);
                green = (level - (level - UNDER) * smooth(1.2, 3.8, age), age);
            }
            t += waves.range(22.0, 42.0) * apart;
        }
        let mut out = Gale {
            green,
            ..Gale::none()
        };
        // Lightning every few seconds; in a wild storm one strike on
        // another, of several bolts. The clouds light up once a strike and
        // no more than thrice a second, however wild: more is a danger to
        // some who watch.
        let mut strikes = dice.clone();
        strikes.next();
        let apart = lightning.apart();
        let (first, gaps, most) = if wild {
            ((0.5, 2.0), (0.35, 2.2), 3.0)
        } else {
            ((2.0, 8.0), (4.0, 14.0), 1.4)
        };
        let mut t = strikes.range(first.0, first.1) * apart;
        while t < HOLD as f32 {
            let mut strike = Dice::new(t.to_bits() as u64 ^ 0x11_9e37);
            let age = into - t;
            if (0.0..STRIKES_FOR + 2.0 * STAGGER.1).contains(&age) {
                // Each a while after the one before it, never two at once.
                let mut since = age;
                for _ in 0..1 + (strike.next() * most) as usize {
                    let bolt = Bolt::strike(&mut strike, since, wild);
                    if (0.0..STRIKES_FOR).contains(&since) {
                        out.show(bolt);
                    }
                    since -= strike.range(STAGGER.0, STAGGER.1);
                }
                let flash = (-age / 0.16).exp() * strike.range(0.10, 0.24);
                out.flash = out.flash.max(flash);
            }
            t += (strikes.range(gaps.0, gaps.1) * apart).max(0.35);
        }
        // The brightest first, whose light the sea throws back.
        out.bolts.sort_by(|a, b| b.bright.total_cmp(&a.bright));
        out
    }

    /// `bolt` in the sky too: in the place of the faintest, if that is fainter.
    fn show(&mut self, bolt: Bolt) {
        let light = |b: &Bolt| b.bright + b.branches;
        let faintest = self
            .bolts
            .iter_mut()
            .min_by(|a, b| light(a).total_cmp(&light(b)));
        if let Some(place) = faintest.filter(|b| light(b) < light(&bolt)) {
            *place = bolt;
        }
    }
}

/// How long a bolt shows, seconds.
const STRIKES_FOR: f32 = 0.7;
/// How long after one bolt of a strike its next comes, seconds: between these.
const STAGGER: (f32, f32) = (0.06, 0.4);

/// The hurricane's great seas, which cross and heap up into hills with valleys
/// between: each its length and height (metres), its way
/// (radians off straight at the ship), and how much of it the ship rides up
/// and how far behind it (radians). The same are drawn (`vs_swell`) and lift
/// the ship, so she dips into those she does not rise to in time.
const SEAS: [[f32; 5]; 5] = [
    [130.0, 6.4, 0.15, 0.70, 0.5],
    [92.0, 4.4, -0.60, 0.45, 0.8],
    [70.0, 3.4, 0.85, 0.30, 0.9],
    [48.0, 2.0, -0.95, 0.12, 1.1],
    [33.0, 1.1, 0.30, 0.05, 1.2],
];

/// What the great seas do to the ship at a moment.
struct Ride {
    /// Each sea's waves a metre along and out, its phase at the ship, and
    /// its height (`swell` in the uniforms); the eye's height over the mean
    /// sea.
    seas: [[f32; 4]; 5],
    eye: f32,
    /// How she leans, the glass looking up or down; radians.
    lean: f32,
    /// The water's line on the glass, field units, how long since it came
    /// over it (seconds), and whether it is running off, 0 to 1.
    line: f32,
    since: f32,
    drains: f32,
    /// How far the seas have got up, 0 to 1, and whether they are getting up
    /// (1) or lying down (0).
    up: [f32; 2],
}

impl Ride {
    /// At `t`, the sea's clock; `often` is how often she dips under.
    fn at(t: f64, often: Often) -> Self {
        let (seas, eye, water, slope) = Self::afloat(t, often);
        let over = |t: f64| {
            let (_, eye, water, _) = Self::afloat(t, often);
            water - eye
        };
        let line = (water - eye).clamp(UNDER, 1.8);
        // Back to when it came over the foot of the glass.
        let mut since = 0.0;
        if line > SHOWS {
            let mut above = line - SHOWS;
            while since < 6.0 {
                let before = over(t - since - 0.1) - SHOWS;
                if before <= 0.0 {
                    since += 0.1 * f64::from(above / (above - before));
                    break;
                }
                above = before;
                since += 0.1;
            }
        }
        // How fast the water falls, metres a second.
        let falls = (over(t - 0.05) - over(t + 0.05)) / 0.1;
        // A sea that strikes shoves her over, and she shudders.
        let hit = since as f32;
        let shove = if line > SHOWS {
            0.05 * (-1.6 * hit).exp() * (hit * 8.0).sin()
        } else {
            0.0
        };
        Self {
            seas,
            eye,
            lean: 0.15 * slope + shove,
            line,
            since: hit,
            drains: smooth(0.0, 1.6, falls),
            up: [1.0, 1.0],
        }
    }

    /// The seas at `t`, the eye's height, the water's at the ship, and how
    /// steeply it rises away from her a little earlier.
    fn afloat(t: f64, often: Often) -> ([[f32; 4]; 5], f32, f32, f32) {
        let rides = match often {
            Often::Off | Often::Rare => 8.0,
            Often::Normal => 5.5,
            Often::Frequent => 4.0,
        };
        let (mut eye, mut water, mut slope) = (rides, 0.0, 0.0);
        let seas = SEAS.map(|[length, height, way, share, behind]| {
            let k = std::f64::consts::TAU / f64::from(length);
            let (along, out) = (k * f64::from(way).sin(), k * f64::from(way).cos());
            let turns = (9.81 * k).sqrt() + along * f64::from(WAY);
            let phase = (turns * t + f64::from(length)).rem_euclid(std::f64::consts::TAU) as f32;
            water += height * Self::profile(phase)[0];
            eye += share * height * Self::profile(phase - behind)[0];
            slope += height * Self::profile(phase - 0.4)[1] * out as f32;
            [along as f32, out as f32, phase, height]
        });
        if often == Often::Off {
            eye = eye.max(water + 1.8);
        }
        (seas, eye, water, slope)
    }

    /// The seas only `much` up, 0 (the flat sea) to 1, as she sails into them
    /// (`coming`) or out of them.
    fn settle(&mut self, much: f32, coming: bool) {
        self.up = [much, f32::from(u8::from(coming))];
        let here = self.stands(0.0, 0.0);
        self.eye = EYE + (self.eye - EYE) * here;
        // Nor is what stands a little way off over her head before she is up.
        for (x, z) in [
            (-3.0, 0.2),
            (0.0, 0.2),
            (3.0, 0.2),
            (-4.0, 4.0),
            (0.0, 4.0),
            (4.0, 4.0),
        ] {
            let clear = self.height(x, z) * self.stands(x, z) + 1.5 - 30.0 * here * here;
            self.eye = self.eye.max(clear);
        }
        self.line = UNDER + (self.line - UNDER) * here;
    }

    /// How high the seas stand `x` metres along from the ship and `z` out, of
    /// their height: what comes is far off and ahead first, and under her last
    /// (`stands` in the shader).
    fn stands(&self, x: f32, z: f32) -> f32 {
        let [much, coming] = self.up;
        let late = 0.7 * 30.0 / (30.0 + z) + 0.3 * (0.5 - 0.6 * x / (z + 15.0)).clamp(0.0, 1.0);
        let come = |much: f32| smooth(0.0, 1.0, (much * 1.5 - late) / 0.5);
        if coming > 0.5 {
            come(much)
        } else {
            1.0 - come(1.0 - much)
        }
    }

    /// How high the sheet of them is there, all of them up (`vs_swell`).
    fn height(&self, x: f32, z: f32) -> f32 {
        let of = |&[a, b, phase, height]: &[f32; 4]| {
            let there = (-z * z * (a * a + b * b) / 570.0).exp();
            height * there * Self::profile(a * x + b * z + phase)[0]
        };
        self.seas.iter().map(of).sum()
    }

    /// Which quads of the sheet (`vs_swell`) nearer ones hide, a bit each in
    /// the order they are drawn; and how high the seas stand against the sky
    /// (height over distance) at the left of the view, its middle and right.
    fn hidden(&self) -> ([[u32; 4]; 21], [f32; 3]) {
        // How high what is nearer reaches, across the view.
        const BINS: usize = 49;
        let [rows, columns] = SHEET;
        let mut before = [f32::MIN; BINS];
        let mut out = [[0u32; 4]; 21];
        let bin_at = |x: f32| (x + 1.0) * 0.5 * (BINS - 1) as f32;
        // A row's corners: how far out they are, how wide apart by their
        // distance, and how high.
        let corners = |row: usize| {
            let z = if row == 0 {
                0.2
            } else {
                2.0 * (row as f32 / 12.0).exp()
            };
            let wide = 0.78 + 2.5 / z;
            let high: Vec<f32> = (0..=columns)
                .map(|k| {
                    let x = (k as f32 / columns as f32 * 2.0 - 1.0) * wide * z;
                    (self.height(x, z) * self.stands(x, z) - self.eye) / z
                })
                .collect();
            (wide, high)
        };
        let mut near = corners(0);
        for row in 0..rows {
            for (b, before) in before.iter_mut().enumerate() {
                let x = b as f32 / (BINS - 1) as f32 * 2.0 - 1.0;
                let k = (x / near.0 + 1.0) * 0.5 * columns as f32;
                let left = (k as usize).min(columns - 1);
                if (0.0..=columns as f32).contains(&k) {
                    let high = near.1[left] + (near.1[left + 1] - near.1[left]) * (k - left as f32);
                    *before = before.max(high);
                }
            }
            let far = corners(row + 1);
            for k in 0..columns {
                let highest = [near.1[k], near.1[k + 1], far.1[k], far.1[k + 1]]
                    .into_iter()
                    .fold(f32::MIN, f32::max);
                let ends = [k, k + 1].map(|k| k as f32 / columns as f32 * 2.0 - 1.0);
                let widest = near.0.max(far.0);
                let from = bin_at(ends[0] * if ends[0] < 0.0 { widest } else { 0.78 });
                let to = bin_at(ends[1] * if ends[1] > 0.0 { widest } else { 0.78 });
                let from = (from.floor() - 1.0).clamp(0.0, (BINS - 1) as f32) as usize;
                let to = (to.ceil() + 1.0).clamp(0.0, (BINS - 1) as f32) as usize;
                let hides = before[from..=to].iter().copied().fold(f32::MAX, f32::min);
                // The last row reaches up to the horizon.
                if row + 1 < rows && highest < hides - 0.004 {
                    let i = (rows - 1 - row) * columns + k;
                    out[i / 128][i / 32 % 4] |= 1 << (i % 32);
                }
            }
            near = far;
        }
        let line = [-0.78, 0.0, 0.78].map(|x| before[bin_at(x).round() as usize].max(0.0));
        (out, line)
    }

    /// A sea's height at `phase`, for one of a metre, and how fast it rises
    /// with it: long hollows between steep crests (`crest` in the shader).
    fn profile(phase: f32) -> [f32; 2] {
        let w = 2.2 * (phase.sin() - 1.0).exp();
        [w - 1.025, w * phase.cos()]
    }
}

/// How far along rain is blown for as far as it falls, to the right: always
/// astern, to the left, as the ship runs through it, and the further the harder
/// it blows.
fn blown(condition: Condition) -> f32 {
    -(0.45 + condition.weather().slant)
}

/// How much less than the rain in the air the drops on the glass are blown
/// along: they cling to it.
const CLINGS: f32 = 0.5;

/// Drops on the glass, at most.
const DROPS: usize = 64;
/// A drop on the glass, field units.
#[derive(Clone, Copy, Debug)]
struct Drop {
    at: [f32; 2],
    radius: f32,
    /// How fast it runs down, field units a second; 0 while it clings.
    speed: f32,
    /// The trail it has left above it.
    trail: f32,
}

/// The rain on the glass: drops landing, clinging, and once big enough
/// running down, gathering the ones in their way and leaving a trail.
#[derive(Default)]
struct Glass {
    drops: Vec<Drop>,
    /// The voyage's clock the drops are for.
    clock: Option<f64>,
}

impl Glass {
    /// The drops `dt` seconds on, in rain of `rain` (0..1) blown at
    /// `slant`, from `dice`.
    fn step(&mut self, dt: f32, rain: f32, slant: f32, dice: &mut Dice) {
        // New drops, more in harder rain; the oldest bead gives way to
        // them when the glass is full.
        let mut landing = rain * 10.0 * dt;
        while landing > 0.0 {
            if dice.next() < landing {
                let r = dice.range(0.0, 1.0).sqrt();
                let a = dice.range(0.0, std::f32::consts::TAU);
                let drop = Drop {
                    at: [r * a.cos(), r * a.sin()],
                    radius: 0.007 + 0.022 * dice.next().powi(3),
                    speed: 0.0,
                    trail: 0.0,
                };
                if self.drops.len() < DROPS {
                    self.drops.push(drop);
                } else if let Some(i) = self.drops.iter().position(|d| d.speed == 0.0) {
                    self.drops.remove(i);
                    self.drops.push(drop);
                }
            }
            landing -= 1.0;
        }
        for d in &mut self.drops {
            if d.speed == 0.0 {
                // Rain on a bead feeds it; a dry glass dries it.
                let dries = if rain > 0.0 { 0.0006 } else { 0.0036 };
                d.radius += (rain * 0.004 * dice.next() - dries) * dt;
                if d.radius > 0.03 {
                    d.speed = 0.02;
                }
            } else {
                d.speed = (d.speed + 0.25 * dt).min(0.32);
                d.at[0] += CLINGS * slant * d.speed * dt + 0.004 * (dice.next() - 0.5);
                d.at[1] -= d.speed * dt;
                d.trail = (d.trail + d.speed * dt).min(0.22);
                // It leaves water behind it.
                d.radius -= 0.004 * dt;
            }
        }
        // A running drop gathers the beads in its way.
        for i in 0..self.drops.len() {
            if self.drops[i].speed == 0.0 {
                continue;
            }
            for j in 0..self.drops.len() {
                if i == j || self.drops[j].radius <= 0.0 {
                    continue;
                }
                let (a, b) = (self.drops[i], self.drops[j]);
                let (dx, dy) = (a.at[0] - b.at[0], a.at[1] - b.at[1]);
                if dx * dx + dy * dy < (a.radius + b.radius).powi(2) {
                    self.drops[i].radius = (a.radius.powi(2) + b.radius.powi(2)).sqrt().min(0.042);
                    self.drops[j].radius = 0.0;
                }
            }
        }
        self.drops
            .retain(|d| d.radius > 0.005 && d.at[0].hypot(d.at[1]) < 1.05);
    }

    /// The drops at the voyage's `clock`, the rain at each moment given by
    /// `rain`: stepped on from where they were, or after a jump (a swipe,
    /// a new visit), made afresh from the half-minute before.
    fn follow(&mut self, clock: f64, rain: impl Fn(f64) -> (f32, f32)) {
        const STEP: f64 = 1.0 / 30.0;
        let from = match self.clock {
            Some(last) if (0.0..5.0).contains(&(clock - last)) => last,
            _ => {
                self.drops.clear();
                clock - 30.0
            }
        };
        let mut dice = Dice::new(clock.to_bits());
        let mut at = from;
        while at < clock {
            let dt = STEP.min(clock - at);
            at += dt;
            let (r, slant) = rain(at);
            self.step(dt as f32, r, slant, &mut dice);
        }
        self.clock = Some(clock);
    }

    /// The drops as the shader takes them.
    fn uniforms(&self) -> [[f32; 4]; DROPS] {
        let mut out = [[0.0; 4]; DROPS];
        for (slot, d) in out.iter_mut().zip(&self.drops) {
            *slot = [d.at[0], d.at[1], d.radius, d.trail];
        }
        out
    }
}

/// The parts of the day, as bits, for which conditions suit which.
const DAWN: u8 = 1;
const MORNING: u8 = 2;
const MIDDAY: u8 = 4;
const AFTERNOON: u8 = 8;
const DUSK: u8 = 16;
const NIGHT: u8 = 32;

/// How far through the day the middle of `stop` is.
fn middle_of(stop: i64) -> f32 {
    ((stop as f64 + 0.5) * HOLD / DAY).rem_euclid(1.0) as f32
}

/// The part of the day at `f`, a fraction of it from dawn.
fn part_of_day(f: f32) -> u8 {
    match f {
        f if f < 0.1 => DAWN,
        f if f < 0.35 => MORNING,
        f if f < 0.55 => MIDDAY,
        f if f < 0.7 => AFTERNOON,
        f if f < 0.8 => DUSK,
        _ => NIGHT,
    }
}

/// When the sun rises and sets, as fractions of the day: in the middle of the
/// day's first stop and of its evening's, for each to have all of it.
const SUNRISE: f32 = 0.5 * (HOLD / DAY) as f32;
const SUNSET: f32 = 0.75;

/// The sun's bearing off the view's middle and its elevation, radians, at
/// `f` through the day: it rises at the left, climbs out of the view over
/// the middle of the day, and sets at the right; at night it is below.
fn sun_at(f: f32) -> (f32, f32) {
    use std::f32::consts::PI;
    let day = SUNSET - SUNRISE;
    let s = (f - SUNRISE) / day;
    if (0.0..=1.0).contains(&s) {
        (-0.45 + 0.9 * s, 0.9 * (PI * s).sin())
    } else {
        // Round behind the ship, to rise at the left again.
        let n = (f - SUNSET).rem_euclid(1.0) / (1.0 - day);
        (0.45 + (2.0 * PI - 0.9) * n, -0.32 * (PI * n).sin())
    }
}

/// The moon's bearing and elevation: up from the end of the day to the
/// morning, a little to the right. It never climbs past the top of the
/// window, whose rim would cut it: it moves so little at its highest that it
/// would stay cut for most of the night.
fn moon_at(f: f32) -> (f32, f32) {
    use std::f32::consts::PI;
    let n = (f - 0.72).rem_euclid(1.0) / 0.42;
    if n <= 1.0 {
        (-0.35 + 0.75 * n, 0.5 * (PI * n).sin())
    } else {
        (0.4, -0.2)
    }
}

/// A direction from its bearing (to the right of the view's middle) and
/// elevation, in the level frame.
fn direction(bearing: f32, elevation: f32) -> [f32; 3] {
    let (se, ce) = elevation.sin_cos();
    let (sb, cb) = bearing.sin_cos();
    [ce * sb, se, ce * cb]
}

/// The ship's clock at `f` through the day: daylight from 06:00 to 20:00.
fn ship_time(f: f32) -> String {
    let day = SUNSET - SUNRISE;
    let hours = if (SUNRISE..SUNSET).contains(&f) {
        6.0 + 14.0 * (f - SUNRISE) / day
    } else {
        20.0 + 10.0 * (f - SUNSET).rem_euclid(1.0) / (1.0 - day)
    };
    let minutes = (hours.rem_euclid(24.0) * 60.0) as u32;
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// What the benchmark calls the part of the day `part`.
fn part_name(part: u8) -> &'static str {
    match part {
        DAWN => "dawn",
        MORNING => "morning",
        MIDDAY => "midday",
        AFTERNOON => "afternoon",
        DUSK => "dusk",
        _ => "night",
    }
}

/// The season, as the north has it: each has weathers of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Season {
    Spring,
    Summer,
    Autumn,
    Winter,
}

const SEASONS: [Season; 4] = [
    Season::Spring,
    Season::Summer,
    Season::Autumn,
    Season::Winter,
];

impl Season {
    fn bit(self) -> u8 {
        1 << self as u8
    }

    fn name(self) -> &'static str {
        match self {
            Season::Spring => "Spring",
            Season::Summer => "Summer",
            Season::Autumn => "Autumn",
            Season::Winter => "Winter",
        }
    }
}

/// The weather, which shapes the sky, the sea and the ship's motion.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Condition {
    CalmDawn,
    TradeWinds,
    Squall,
    Gale,
    Fog,
    MoonlitNight,
    HighLatitude,
    Landfall,
    Doldrums,
    StarryNight,
    Snow,
    Thunderhead,
    Thunderstorm,
    Hurricane,
    LightningStorm,
}

/// The kinds of cloud (`form` in `porthole_clouds.wgsl`, in this order).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Clouds {
    /// Fair-weather cumulus, small and flat-based.
    Fair,
    /// Cumulus heaped up into towers.
    Towers,
    /// Cumulus in rows down the wind.
    Streets,
    /// High wisps.
    Cirrus,
    /// A mackerel sky: a high field of small puffs.
    Mackerel,
    /// Low layers in long bands.
    Bands,
    /// Smooth lens-shaped stacks.
    Lenses,
    /// Hardly any.
    Few,
    /// An overcast in soft rolls.
    Rolls,
    /// A dark, heavy one with ragged swellings.
    Storm,
    /// One with pouches hanging from it.
    Mammatus,
    /// Torn scud driving under one.
    Scud,
    /// A thunderhead far off, over small cumulus.
    Thunderhead,
    /// None at all.
    Clear,
}

impl Clouds {
    const ALL: [Self; 14] = [
        Self::Fair,
        Self::Towers,
        Self::Streets,
        Self::Cirrus,
        Self::Mackerel,
        Self::Bands,
        Self::Lenses,
        Self::Few,
        Self::Rolls,
        Self::Storm,
        Self::Mammatus,
        Self::Scud,
        Self::Thunderhead,
        Self::Clear,
    ];
}

/// What a condition is like.
struct Weather {
    condition: Condition,
    name: &'static str,
    what: &'static str,
    /// The parts of the day it comes in.
    when: u8,
    /// The clouds it may have, one kind a stop; how much they dim the light.
    clouds: &'static [Clouds],
    overcast: f32,
    /// The wind, Beaufort, and its quarter.
    force: u8,
    wind: &'static str,
    /// The sea state, as the HUD gives it.
    sea: &'static str,
    /// How far one sees, metres.
    visibility: f32,
    /// The ship's roll, degrees either way, and its period, seconds.
    roll: f32,
    period: f32,
    /// The barometer, hPa.
    pressure: f32,
    /// The water's own colour, at full daylight.
    water: [f32; 3],
    /// A tint over the haze (fog's white, the cold of the high latitudes).
    haze: [f32; 3],
    /// The waves: the swell's and the chop's heights and lengths, metres;
    /// how smooth the sea is for the glitter; the height (of the wave
    /// tile's two layers) past which they break.
    waves: [f32; 4],
    smooth: f32,
    breaking: f32,
    /// How hard it rains at the stop's height (0..1), and the wind's slant
    /// on the drops and the streaks.
    rain: f32,
    slant: f32,
}

const WEATHERS: [Weather; 15] = [
    Weather {
        condition: Condition::CalmDawn,
        name: "Calm dawn",
        what: "A long glassy swell",
        when: DAWN,
        clouds: &[
            Clouds::Bands,
            Clouds::Mackerel,
            Clouds::Cirrus,
            Clouds::Clear,
        ],
        overcast: 0.0,
        force: 1,
        wind: "Light airs",
        sea: "Calm",
        visibility: 30_000.0,
        roll: 0.8,
        period: 11.0,
        pressure: 1022.0,
        water: [0.012, 0.03, 0.05],
        haze: [1.0, 1.0, 1.0],
        waves: [0.5, 0.02, 70.0, 6.0],
        smooth: 1400.0,
        breaking: 9.0,
        rain: 0.0,
        slant: 0.0,
    },
    Weather {
        condition: Condition::TradeWinds,
        name: "Trade winds",
        what: "Fair-weather cumulus",
        when: MORNING | MIDDAY | AFTERNOON,
        clouds: &[Clouds::Fair, Clouds::Streets, Clouds::Towers, Clouds::Clear],
        overcast: 0.05,
        force: 5,
        wind: "ENE",
        sea: "Moderate",
        visibility: 40_000.0,
        roll: 2.5,
        period: 8.0,
        pressure: 1018.0,
        water: [0.006, 0.03, 0.08],
        haze: [1.0, 1.0, 1.0],
        waves: [1.4, 0.3, 34.0, 7.0],
        smooth: 500.0,
        breaking: 0.76,
        rain: 0.0,
        slant: 0.0,
    },
    Weather {
        condition: Condition::Squall,
        name: "Squall",
        what: "A grey wall coming in",
        when: MIDDAY | AFTERNOON,
        clouds: &[Clouds::Rolls, Clouds::Storm],
        overcast: 0.6,
        force: 7,
        wind: "SW",
        sea: "Rough",
        visibility: 6_000.0,
        roll: 4.0,
        period: 7.0,
        pressure: 1004.0,
        water: [0.01, 0.025, 0.035],
        haze: [0.85, 0.88, 0.92],
        waves: [2.0, 0.45, 30.0, 6.0],
        smooth: 300.0,
        breaking: 0.7,
        rain: 1.0,
        slant: 0.25,
    },
    Weather {
        condition: Condition::Gale,
        name: "Gale",
        what: "Torn cloud and breaking seas",
        when: MIDDAY | AFTERNOON | NIGHT,
        clouds: &[Clouds::Scud, Clouds::Storm],
        overcast: 0.8,
        force: 9,
        wind: "WNW",
        sea: "Very rough",
        visibility: 3_000.0,
        roll: 7.0,
        period: 9.0,
        pressure: 978.0,
        water: [0.012, 0.03, 0.028],
        haze: [0.8, 0.84, 0.86],
        waves: [5.5, 0.8, 40.0, 7.0],
        smooth: 200.0,
        breaking: 0.6,
        rain: 0.55,
        slant: 0.6,
    },
    Weather {
        condition: Condition::Fog,
        name: "Fog",
        what: "The sea fades within a cable",
        when: DAWN | MORNING | NIGHT,
        clouds: &[Clouds::Rolls],
        overcast: 0.7,
        force: 2,
        wind: "S",
        sea: "Smooth",
        visibility: 350.0,
        roll: 1.0,
        period: 10.0,
        pressure: 1012.0,
        water: [0.014, 0.025, 0.03],
        haze: [1.05, 1.05, 1.05],
        waves: [0.4, 0.05, 50.0, 6.0],
        smooth: 1000.0,
        breaking: 9.0,
        rain: 0.0,
        slant: 0.0,
    },
    Weather {
        condition: Condition::MoonlitNight,
        name: "Moonlit night",
        what: "Stars to the horizon",
        when: NIGHT,
        clouds: &[
            Clouds::Fair,
            Clouds::Mackerel,
            Clouds::Cirrus,
            Clouds::Clear,
        ],
        overcast: 0.0,
        force: 3,
        wind: "E",
        sea: "Slight",
        visibility: 30_000.0,
        roll: 1.6,
        period: 9.0,
        pressure: 1019.0,
        water: [0.006, 0.02, 0.05],
        haze: [1.0, 1.0, 1.0],
        waves: [0.8, 0.15, 40.0, 6.0],
        smooth: 700.0,
        breaking: 0.88,
        rain: 0.0,
        slant: 0.0,
    },
    Weather {
        condition: Condition::HighLatitude,
        name: "High latitude",
        what: "Cold, clear, a low sun",
        when: MORNING | MIDDAY | AFTERNOON | DUSK | NIGHT,
        clouds: &[Clouds::Cirrus, Clouds::Lenses, Clouds::Bands, Clouds::Clear],
        overcast: 0.1,
        force: 4,
        wind: "N",
        sea: "Moderate",
        visibility: 35_000.0,
        roll: 2.0,
        period: 9.0,
        pressure: 1009.0,
        water: [0.008, 0.028, 0.045],
        haze: [0.88, 0.95, 1.05],
        waves: [1.2, 0.25, 36.0, 6.0],
        smooth: 600.0,
        breaking: 0.82,
        rain: 0.0,
        slant: 0.0,
    },
    Weather {
        condition: Condition::Landfall,
        name: "Sunset landfall",
        what: "An island against the sky",
        when: DUSK,
        clouds: &[
            Clouds::Fair,
            Clouds::Mackerel,
            Clouds::Cirrus,
            Clouds::Lenses,
            Clouds::Clear,
        ],
        overcast: 0.0,
        force: 3,
        wind: "SE",
        sea: "Slight",
        visibility: 30_000.0,
        roll: 1.5,
        period: 9.0,
        pressure: 1016.0,
        water: [0.008, 0.03, 0.06],
        haze: [1.0, 1.0, 1.0],
        waves: [0.8, 0.12, 45.0, 6.0],
        smooth: 800.0,
        breaking: 0.88,
        rain: 0.0,
        slant: 0.0,
    },
    Weather {
        condition: Condition::Doldrums,
        name: "Doldrums",
        what: "Not a breath of wind",
        when: MORNING | MIDDAY | AFTERNOON,
        clouds: &[Clouds::Towers, Clouds::Fair, Clouds::Clear],
        overcast: 0.0,
        force: 0,
        wind: "Calm",
        sea: "Glassy",
        visibility: 24_000.0,
        roll: 0.4,
        period: 13.0,
        pressure: 1011.0,
        water: [0.008, 0.035, 0.07],
        haze: [1.02, 1.0, 0.94],
        waves: [0.3, 0.01, 80.0, 5.0],
        smooth: 2600.0,
        breaking: 9.0,
        rain: 0.0,
        slant: 0.0,
    },
    Weather {
        condition: Condition::StarryNight,
        name: "Starry night",
        what: "No moon; the Milky Way overhead",
        when: NIGHT,
        clouds: &[Clouds::Few, Clouds::Clear],
        overcast: 0.0,
        force: 2,
        wind: "SE",
        sea: "Smooth",
        visibility: 50_000.0,
        roll: 1.2,
        period: 10.0,
        pressure: 1021.0,
        water: [0.004, 0.012, 0.025],
        haze: [1.0, 1.0, 1.0],
        waves: [0.8, 0.12, 50.0, 6.0],
        smooth: 900.0,
        breaking: 9.0,
        rain: 0.0,
        slant: 0.0,
    },
    Weather {
        condition: Condition::Snow,
        name: "Snow showers",
        what: "Snow driving past the glass",
        when: MORNING | MIDDAY | AFTERNOON,
        clouds: &[Clouds::Rolls, Clouds::Storm],
        overcast: 0.7,
        force: 6,
        wind: "NNE",
        sea: "Moderate",
        visibility: 2_600.0,
        roll: 2.8,
        period: 8.0,
        pressure: 999.0,
        water: [0.008, 0.02, 0.03],
        haze: [0.92, 0.95, 1.0],
        waves: [1.6, 0.3, 32.0, 6.0],
        smooth: 400.0,
        breaking: 0.8,
        rain: 0.0,
        slant: 0.0,
    },
    Weather {
        condition: Condition::Thunderhead,
        name: "Thunderhead",
        what: "A storm towering far off",
        when: AFTERNOON | DUSK | NIGHT,
        clouds: &[Clouds::Thunderhead],
        overcast: 0.0,
        force: 3,
        wind: "SW",
        sea: "Slight",
        visibility: 40_000.0,
        roll: 1.8,
        period: 8.5,
        pressure: 1011.0,
        water: [0.006, 0.028, 0.07],
        haze: [1.0, 1.0, 1.0],
        waves: [1.1, 0.25, 36.0, 6.5],
        smooth: 600.0,
        breaking: 0.85,
        rain: 0.0,
        slant: 0.0,
    },
    Weather {
        condition: Condition::Thunderstorm,
        name: "Thunderstorm",
        what: "Lightning overhead, the rain in sheets",
        when: AFTERNOON | DUSK | NIGHT,
        clouds: &[Clouds::Mammatus, Clouds::Storm],
        overcast: 0.92,
        force: 7,
        wind: "SW",
        sea: "Rough",
        visibility: 2_500.0,
        roll: 4.5,
        period: 8.0,
        pressure: 996.0,
        water: [0.006, 0.014, 0.02],
        haze: [0.36, 0.4, 0.48],
        waves: [3.0, 0.6, 34.0, 6.0],
        smooth: 260.0,
        breaking: 0.66,
        rain: 0.9,
        slant: 0.35,
    },
    Weather {
        condition: Condition::Hurricane,
        name: "Hurricane",
        what: "Seas like hills, and the ship under them",
        when: MIDDAY | AFTERNOON | NIGHT,
        clouds: &[Clouds::Scud, Clouds::Storm],
        overcast: 0.97,
        force: 12,
        wind: "E",
        sea: "Phenomenal",
        visibility: 3_000.0,
        roll: 13.0,
        period: 11.0,
        pressure: 952.0,
        water: [0.008, 0.02, 0.018],
        haze: [0.4, 0.46, 0.44],
        waves: [8.5, 1.8, 52.0, 7.5],
        smooth: 120.0,
        breaking: 0.3,
        rain: 0.85,
        slant: 0.9,
    },
    Weather {
        condition: Condition::LightningStorm,
        name: "Lightning storm",
        what: "Bolt upon bolt, the whole sky alight",
        when: AFTERNOON | DUSK | NIGHT,
        clouds: &[Clouds::Storm, Clouds::Mammatus],
        overcast: 0.92,
        force: 8,
        wind: "S",
        sea: "Rough",
        visibility: 4_500.0,
        roll: 4.5,
        period: 8.0,
        pressure: 988.0,
        water: [0.006, 0.014, 0.022],
        haze: [0.40, 0.42, 0.54],
        waves: [3.4, 0.7, 36.0, 6.0],
        smooth: 260.0,
        breaking: 0.66,
        rain: 0.55,
        slant: 0.4,
    },
];

/// Where the baked Milky Way is kept: a file named for the shader it was
/// baked with, so a changed shader bakes it again; none if the cache is
/// off (`SPOTIFY_ROUND_BAKE_CACHE=0`) or there is nowhere to keep it.
fn galaxy_file() -> Option<std::path::PathBuf> {
    if std::env::var("SPOTIFY_ROUND_BAKE_CACHE").as_deref() == Ok("0") {
        return None;
    }
    // FNV-1a over the shader's source.
    let hash = SHADER.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    let dirs = directories::ProjectDirs::from("", "", "spotify-round")?;
    Some(
        dirs.cache_dir()
            .join("bakes")
            .join(format!("porthole-galaxy-{hash:016x}.bin")),
    )
}

/// A pipeline: the condition it draws, what of the sky is in view (the
/// sun's disc, the moon, the stars), whether drops are on the glass and,
/// for the gale, what is happening (lightning 1, green water 2), as the
/// shader's override constants. Each has only what it shows, and only
/// those that come up are made: the overcast conditions never show the
/// sky's lights; by day the sun and the moon each may or may not be in
/// view, by night the stars are out with the moon or without; only the
/// squall and the gale wet the glass. Lightning and green water at once
/// draw the green water alone. Under the mist at a change of stop the
/// stars are out of sight, but not the aurora.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pipeline {
    condition: Condition,
    sun: bool,
    moon: bool,
    stars: bool,
    drops: bool,
    events: u32,
    mist: bool,
    aurora: bool,
    /// Whether its weather is turning to the next or from the last: only then
    /// has it any of the blending.
    turning: bool,
    /// Whether that one's sea has whitecaps, or crests on the horizon, where
    /// its own has not.
    rough: bool,
}

/// What a frame is made of, one over another in this order: the sea and the
/// sky, the lightning, a hurricane's great seas (it has no other), the rain or the snow, the drops on the glass, the mist or a wave
/// over it all, and the window's rim.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Over {
    /// The sea's strips, each a pipeline with only what shows there (`ZONE`).
    Far,
    Middle,
    Near,
    /// The corners past the glass, which the great seas are not to be in.
    Corners,
    Swell,
    Sky,
    Stars,
    /// Glows and smoke over the horizon.
    Soft,
    Bolts,
    Rain,
    Flakes,
    Drops,
    Mist,
    /// The sea over the glass: under its line; the spray over it as it comes,
    /// and the film it leaves as it goes.
    Under,
    Spray,
    Film,
    Rim,
}

/// How many stars are strewn over the sky ahead (`vs_star`).
const STARS: u32 = 1200;
/// How many flakes of snow are in the air (`vs_flake`).
const FLAKES: u32 = 4200;
/// The cells `vs_rain` looks for a streak in, and the quads of a ring round
/// the glass (`ring` in the shader).
const STREAKS: u32 = 338 * 12;
const RING: u32 = 64;
/// The quads of the sea and the sky: four rings of 32, for the bevel's bend to
/// be worked out at their corners (`part` in the shader).
const PART: u32 = 4 * 32;
/// The quads of the great seas (`vs_swell`), and the pieces `vs_bolt` makes a
/// bolt and its branches of.
const PATCHES: u32 = (SHEET[0] * SHEET[1]) as u32;
/// Those quads, out from the ship and across.
const SHEET: [usize; 2] = [96, 28];
const PIECES: u32 = 32 + 7 * 12 + 14 * 6 + 8 + 7 * 3;

impl Pipeline {
    /// The pipelines that come up: for each condition, what of the sky is
    /// in view at every moment of the stops it can hold (the sun's and the
    /// moon's paths are the day's alone), with drops or without where it
    /// rains, and the gale's events; and what of those may be while an arrival
    /// is hidden, in a stop's first seconds.
    fn all() -> Vec<Pipeline> {
        let mut out: Vec<Pipeline> = Vec::new();
        let stops = (DAY / HOLD) as i64;
        let may_be_rough = |stop: i64| {
            let part = part_of_day(middle_of(stop));
            let comes = WEATHERS.iter().filter(|w| w.when & part != 0);
            comes.map(|w| w.condition).any(Condition::is_rough)
        };
        for w in &WEATHERS {
            let condition = w.condition;
            for stop in 0..stops {
                if w.when & part_of_day(middle_of(stop)) == 0 {
                    continue;
                }
                for k in 0..=100 {
                    let into = k as f32 * HOLD as f32 / 100.0;
                    let f = ((stop as f64 * HOLD + into as f64) / DAY) as f32;
                    let (sun, moon, stars) = Self::sky(condition, f.rem_euclid(1.0));
                    let misted = into <= MIST_OUT;
                    let turns = into < TURN || into > HOLD as f32 - TURN;
                    let aurora = stars && condition == Condition::HighLatitude;
                    for (mist, turning, rough) in [
                        (false, false, false),
                        (true, false, false),
                        (false, true, false),
                        (false, true, true),
                    ] {
                        if rough && !condition.roughens() {
                            continue;
                        }
                        // (Only calm weather comes at some hours.)
                        let beside = stop + if into < TURN { -1 } else { 1 };
                        if rough && !may_be_rough(beside) {
                            continue;
                        }
                        if mist && !misted || turning && !turns {
                            continue;
                        }
                        let mut add = |drops: bool, events: u32| {
                            let p = Pipeline {
                                condition,
                                sun,
                                moon,
                                // The stars fade as the mist comes.
                                stars: stars && !mist,
                                drops,
                                events,
                                mist,
                                aurora,
                                turning,
                                rough,
                            };
                            if !out.contains(&p) {
                                out.push(p);
                            }
                        };
                        // (The rain comes in after its cloud.)
                        if turning || mist || !condition.lightning() {
                            add(false, 0);
                        }
                        if w.rain > 0.0 {
                            add(true, 0);
                        }
                        if condition.lightning() && !mist {
                            add(true, 1);
                        }
                        if condition.gale() && !mist || condition.towering() {
                            add(true, 2);
                        }
                    }
                }
            }
        }
        out
    }

    /// What of the sky is in view at `f` through the day under `condition`
    /// (a little past the glass, for the roll): the sun's disc, the moon,
    /// the stars. The overcast conditions show none of them.
    fn sky(condition: Condition, f: f32) -> (bool, bool, bool) {
        if !condition.clear() {
            return (false, false, false);
        }
        let in_view = |(bearing, elevation): (f32, f32)| {
            (-0.03..0.85).contains(&elevation) && bearing.abs() < 0.75
        };
        let night = sun_at(f).1 < -0.04;
        // A starry night is a moonless one.
        let moon = condition != Condition::StarryNight && in_view(moon_at(f));
        (!night && in_view(sun_at(f)), moon, night)
    }

    /// The pipeline of `pipelines` to draw `wanted` with: itself, or the
    /// one with least more than it; none if none has all it needs.
    fn choose(pipelines: &[Pipeline], wanted: Pipeline) -> Option<usize> {
        let covers = |p: &Pipeline| {
            p.condition == wanted.condition
                && p.events == wanted.events
                && p.turning == wanted.turning
                && p.rough == wanted.rough
                && p.sun >= wanted.sun
                && p.moon >= wanted.moon
                && p.stars >= wanted.stars
                && p.drops >= wanted.drops
                && p.mist >= wanted.mist
                && p.aurora >= wanted.aurora
        };
        let extra = |p: &Pipeline| {
            [p.sun, p.moon, p.stars, p.drops, p.mist, p.aurora]
                .iter()
                .filter(|&&b| b)
                .count()
        };
        pipelines
            .iter()
            .enumerate()
            .filter(|(_, p)| covers(p))
            .min_by_key(|(_, p)| extra(p))
            .map(|(i, _)| i)
    }

    /// Likewise, but where there is none (as the hour runs on fast to the next
    /// stop's) one without what of the sky's lights it cannot have.
    fn nearest(pipelines: &[Pipeline], wanted: Pipeline) -> Option<usize> {
        (0..8u32).find_map(|without| {
            let keeps = |bit: u32| without & bit == 0;
            let wanted = Pipeline {
                sun: wanted.sun && keeps(1),
                moon: wanted.moon && keeps(2),
                stars: wanted.stars && keeps(4),
                aurora: wanted.aurora && keeps(4),
                ..wanted
            };
            Self::choose(pipelines, wanted)
        })
    }

    /// What it shows besides its weather, for the benchmark's labels: no
    /// two pipelines of a weather show the same.
    fn shows(self) -> String {
        [
            (self.sun, "sun"),
            (self.moon, "moon"),
            (self.stars, "stars"),
            (self.aurora, "aurora"),
            (self.drops, "wet glass"),
            (self.events == 1, "lightning"),
            (self.events == 2, "green water"),
            (self.mist, "mist"),
            (self.turning, "turning"),
            (self.rough, "rough"),
        ]
        .iter()
        .filter(|(shown, _)| *shown)
        .map(|(_, what)| format!(" · {what}"))
        .collect()
    }

    /// What the sky's pipeline draws of it: all but what is laid over it
    /// ([`Over`]), and the aurora, in the heavens drawn ahead.
    fn glass(self) -> Pipeline {
        Pipeline {
            drops: false,
            aurora: false,
            mist: false,
            ..self
        }
    }

    /// What its frame is made of, and the pipeline each is drawn with.
    fn over(self) -> Vec<(Over, Pipeline)> {
        // The rain and the mist look the same in every weather; but what is
        // drawn with the great seas has a depth (`Overlay::hides`).
        let any = Pipeline {
            condition: if self.condition.towering() {
                self.condition
            } else {
                Condition::CalmDawn
            },
            sun: false,
            moon: false,
            stars: false,
            drops: false,
            events: 0,
            mist: false,
            aurora: false,
            turning: false,
            rough: false,
        };
        let wet = Pipeline {
            drops: true,
            ..self.glass()
        };
        // What of it turns is in the heavens, or its light's strength, but for
        // the seas that stand against it.
        let heaves = self.condition.heaves() || self.rough;
        let sky = Pipeline {
            turning: self.turning && heaves,
            ..self.glass()
        };
        // The sea glitters with whatever light there is, seen or not.
        let sea = Pipeline {
            sun: false,
            moon: false,
            stars: false,
            ..self.glass()
        };
        [
            (!self.condition.towering(), Over::Far, sea),
            (!self.condition.towering(), Over::Middle, sea),
            (!self.condition.towering(), Over::Near, sea),
            // The great seas hide what is behind them: nearest first, the sky
            // last (`Overlay::hides`).
            (self.condition.towering(), Over::Corners, any),
            (self.condition.towering(), Over::Swell, sea),
            (true, Over::Sky, sky),
            (self.stars, Over::Stars, any),
            (self.condition.weather().rain == 0.0, Over::Soft, any),
            (self.events == 1, Over::Bolts, any),
            (self.condition.weather().rain > 0.0, Over::Rain, any),
            (self.condition == Condition::Snow, Over::Flakes, any),
            (self.drops, Over::Drops, wet),
            (self.mist, Over::Mist, any),
            (self.mist || self.events == 2, Over::Under, any),
            (self.mist || self.events == 2, Over::Spray, any),
            (self.mist || self.events == 2, Over::Film, any),
            // Snow lies on the window's ledge.
            (
                true,
                Over::Rim,
                if self.condition == Condition::Snow {
                    Pipeline {
                        condition: self.condition,
                        ..any
                    }
                } else {
                    any
                },
            ),
        ]
        .into_iter()
        .filter(|(shown, ..)| *shown)
        .map(|(_, what, with)| (what, with))
        .collect()
    }

    fn constants(self) -> [(&'static str, f64); 8] {
        let flag = |b: bool| if b { 1.0 } else { 0.0 };
        [
            ("CONDITION", self.condition.index() as f64),
            ("SUN", flag(self.sun)),
            ("MOON", flag(self.moon)),
            ("STARS", flag(self.stars)),
            ("DROPS", flag(self.drops)),
            ("EVENTS", self.events as f64),
            ("TURNING", flag(self.turning)),
            ("ROUGH", flag(self.rough)),
        ]
    }
}

/// What the heavens are drawn with (`fs_heavens`): a pipeline for each kind of
/// sky and strip its clouds are in, which has nothing else in it; and one for
/// each kind turning to another, or from it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Heaven {
    /// A weather whose sky is drawn the same.
    like: Condition,
    /// The strip its clouds are in, if it is settled.
    strip: usize,
    turning: bool,
    /// Whether there are banks of fog, its own or the other's.
    banks: bool,
    /// Whether the sun rises or sets in it.
    dusk: bool,
}

impl Heaven {
    fn of(condition: Condition, strip: usize, beside: Option<Condition>, dusk: bool) -> Self {
        let turning = beside.is_some();
        let veiled = condition.weather().rain > 0.0 || condition == Condition::Snow;
        let like = match condition {
            // (Of snow there are sheets in it.)
            Condition::HighLatitude | Condition::Fog | Condition::Snow => condition,
            _ if condition.lightning() => Condition::Gale,
            // (How much is veiled is blended as it turns.)
            _ if veiled && !turning => Condition::Squall,
            _ => Condition::CalmDawn,
        };
        let fog = Condition::Fog;
        Self {
            like,
            strip: if turning { 0 } else { strip },
            turning,
            banks: condition == fog || beside == Some(fog),
            dusk,
        }
    }

    /// Every one that comes up.
    fn all() -> Vec<Self> {
        let mut out = Vec::new();
        for condition in WEATHERS.iter().map(|w| w.condition) {
            for dusk in [false, true] {
                let settled = [0, 1].map(|strip| Self::of(condition, strip, None, dusk));
                let turning = WEATHERS
                    .iter()
                    .map(|w| Self::of(condition, 0, Some(w.condition), dusk));
                for heaven in settled.into_iter().chain(turning) {
                    if !out.contains(&heaven) {
                        out.push(heaven);
                    }
                }
            }
        }
        out
    }

    fn constants(self) -> [(&'static str, f64); 5] {
        [
            ("CONDITION", self.like.index() as f64),
            ("TURNING", f64::from(u8::from(self.turning))),
            ("BANKS", f64::from(u8::from(self.banks))),
            ("STRIP_ROW", f64::from(STRIPS[self.strip])),
            ("DUSK", f64::from(u8::from(self.dusk))),
        ]
    }
}

impl Condition {
    /// Its index in [`WEATHERS`], as `CONDITION` in the shader.
    fn index(self) -> usize {
        self as usize
    }

    fn weather(self) -> &'static Weather {
        &WEATHERS[self.index()]
    }

    /// Whether it blows a gale or worse: foam streaked down the wind, seas
    /// coming green over the glass (`gale()` in the shader).
    fn gale(self) -> bool {
        matches!(self, Condition::Gale | Condition::Hurricane)
    }

    /// The seasons it comes in, a bit each ([`Season::bit`]).
    fn seasons(self) -> u8 {
        let [spring, summer, autumn, winter] = SEASONS.map(Season::bit);
        match self {
            // The warm, settled half of the year.
            Condition::TradeWinds | Condition::Squall => spring | summer | autumn,
            // The north's stormy half, its ice and its aurora.
            Condition::Gale | Condition::HighLatitude => autumn | winter | spring,
            Condition::Snow => winter,
            // Thunder takes warm air, and the wildest the hottest; calms too.
            Condition::Thunderstorm => spring | summer | autumn,
            Condition::Thunderhead => spring | summer,
            Condition::LightningStorm | Condition::Doldrums => summer,
            // June to November.
            Condition::Hurricane => summer | autumn,
            Condition::CalmDawn
            | Condition::Fog
            | Condition::MoonlitNight
            | Condition::Landfall
            | Condition::StarryNight => spring | summer | autumn | winter,
        }
    }

    /// Whether it comes in `season`, at the part `part` of the day.
    fn comes(self, season: Season, part: u8) -> bool {
        self.seasons() & season.bit() != 0 && self.weather().when & part != 0
    }

    /// Whether its sky shows the sun's disc, the moon and the stars.
    fn clear(self) -> bool {
        !matches!(
            self,
            Condition::Squall
                | Condition::Gale
                | Condition::Fog
                | Condition::Snow
                | Condition::Thunderstorm
                | Condition::Hurricane
                | Condition::LightningStorm
        )
    }

    /// Whether its cloud has the light's glow in it (not `sunless()` in the
    /// shader); whether there is a path of light on its sea (not `pathless()`).
    fn sunny(self) -> bool {
        !self.lightning()
    }

    fn glitters(self) -> bool {
        self.sunny() || self == Condition::Gale
    }

    /// Whether its seas break (not `calm()` in the shader); whether the far
    /// ones stand over the horizon (`heaving()`), and whether they glow
    /// (`glowing()`).
    fn breaks(self) -> bool {
        !matches!(
            self,
            Condition::CalmDawn | Condition::Fog | Condition::Doldrums
        )
    }

    fn heaves(self) -> bool {
        self.weather().force >= 4 && !self.towering()
    }

    /// Whether its sea has what [`Pipeline::rough`] adds to a calmer one's.
    fn is_rough(self) -> bool {
        self.heaves() || self.breaks()
    }

    /// Whether its sea lacks something of a rough one's that it has as it turns
    /// to one or from one.
    fn roughens(self) -> bool {
        !self.towering() && !(self.heaves() && self.breaks())
    }

    fn glows(self) -> bool {
        matches!(self, Condition::MoonlitNight | Condition::StarryNight)
    }

    /// Whether its seas tower over the ship (`towering()` in the shader).
    fn towering(self) -> bool {
        self == Condition::Hurricane
    }

    /// Whether lightning strikes in it (`lightning()` in the shader).
    fn lightning(self) -> bool {
        self.gale() || matches!(self, Condition::Thunderstorm | Condition::LightningStorm)
    }
}

/// The light of the sky at one moment, from the sun's and the moon's
/// heights and the weather.
struct Light {
    zenith: [f32; 3],
    horizon: [f32; 3],
    glow: [f32; 3],
    sun: [f32; 3],
    moon: [f32; 3],
    stars: f32,
    /// How bright the day is, 0 at night to 1.
    day: f32,
    cloud_shade: [f32; 3],
    cloud_lit: [f32; 3],
    /// The sun's disc, which one can look at as it rises and sets.
    disc: [f32; 3],
    /// The sunrise or the sunset (`dusk` in the uniforms): how much there is of
    /// it, whether it rises (0) or sets (1), its hue and its rays.
    dusk: [f32; 4],
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The view's ray through point `p` of the glass, as the shader's `ray`
/// works it out with the same `view`.
fn ray(p: [f32; 2], view: [f32; 4]) -> [f32; 3] {
    let [ct, st, c, s] = view;
    let q = [
        (ct * p[0] + st * p[1]) * LENS,
        (ct * p[1] - st * p[0]) * LENS,
    ];
    let d = [q[0], q[1] * c + s, c - q[1] * s];
    scale3(d, 1.0 / dot3(d, d).sqrt())
}

/// The point of the glass the view sees `d` through (`ray` the other way),
/// if it is ahead.
fn glass_point(d: [f32; 3], view: [f32; 4]) -> Option<[f32; 2]> {
    let (level, ahead) = on_level(d, view);
    (ahead > 1e-3).then(|| rolled(level, view))
}

/// Where `d` (from the eye: x right, y up, z out) falls on the glass held
/// level, before the roll (`level` in the shader); and how far ahead it is,
/// at or below 0 if behind.
fn on_level(d: [f32; 3], view: [f32; 4]) -> ([f32; 2], f32) {
    let [_, _, c, s] = view;
    let ahead = d[1] * s + d[2] * c;
    (
        [d[0] / ahead / LENS, (d[1] * c - d[2] * s) / ahead / LENS],
        ahead,
    )
}

/// The point of the glass that `level` is on, turned by the view's roll.
fn rolled(level: [f32; 2], view: [f32; 4]) -> [f32; 2] {
    let [ct, st, _, _] = view;
    [ct * level[0] - st * level[1], st * level[0] + ct * level[1]]
}

fn scale3(a: [f32; 3], k: f32) -> [f32; 3] {
    a.map(|v| v * k)
}

fn grey(a: [f32; 3]) -> [f32; 3] {
    let l = 0.3 * a[0] + 0.55 * a[1] + 0.15 * a[2];
    [l * 0.92, l * 0.95, l]
}

/// What a stop's weather makes of the air and the sea at a moment, which mixes
/// with the next one's as the one turns to the other.
struct Air {
    light: Light,
    overcast: f32,
    water: [f32; 3],
    /// The natural logarithms of how far one sees and how smooth the sea is.
    sees: f32,
    smooth: f32,
    waves: [f32; 4],
    breaking: f32,
    /// How far the far seas heave over the horizon.
    heave: f32,
    /// The light the sea glitters with.
    glint: [f32; 3],
    /// The view's pitch and the horizon's tilt.
    pitch: f32,
    tilt: f32,
    /// How much less the rain or the snow veils the clouds than the sea; how
    /// much of a fog's banks there is.
    veil: f32,
    banks: f32,
}

impl Air {
    /// How steep its swell and its chop are, where they break and how far they
    /// heave over the horizon. The tile's slopes are an eighth of its height's
    /// over its side, and it holds about three crests: a wave's length is a
    /// third of it; its rounded trains are gentler than their heights, so half
    /// as steep again.
    fn sea(&self) -> [f32; 4] {
        let [swell, chop, long, short] = self.waves;
        [
            4.0 * swell / long,
            4.0 * chop / short,
            self.breaking,
            self.heave,
        ]
    }

    /// It with `next`'s: `air` of that in the sky and the light, `sea` of it in
    /// the sea.
    fn mix(&self, next: &Self, air: f32, sea: f32) -> Self {
        let to = |a: f32, b: f32, t: f32| a + (b - a) * t;
        Self {
            light: self.light.mix(&next.light, air),
            overcast: to(self.overcast, next.overcast, air),
            water: mix3(self.water, next.water, air),
            sees: to(self.sees, next.sees, air),
            smooth: to(self.smooth, next.smooth, sea),
            waves: [0, 1, 2, 3].map(|i| to(self.waves[i], next.waves[i], sea)),
            breaking: to(self.breaking, next.breaking, sea),
            heave: to(self.heave, next.heave, sea),
            glint: mix3(self.glint, next.glint, air),
            pitch: to(self.pitch, next.pitch, sea),
            tilt: to(self.tilt, next.tilt, sea),
            veil: to(self.veil, next.veil, air),
            banks: to(self.banks, next.banks, air),
        }
    }
}

/// How far the next weather's sky has come at a bearing and the sine of an
/// elevation, as `front` (`turn.xy` of the uniforms) has it: `come` in the
/// shader, but for its ragged edge.
fn sky_come(front: [f32; 2], bearing: f32, elevation: f32) -> f32 {
    let [much, soft] = front;
    let up = (elevation.max(0.0) / STRIP_TOP).sqrt();
    let late = (0.66 * up + 0.16 * (0.5 - 0.9 * bearing) + 0.07).clamp(0.0, 1.0);
    smooth(0.0, 1.0, (much * (1.0 + soft) - late) / soft)
}

/// How many times the swell's tile the tile of its sets is.
const SETS: f32 = 5.0;

/// Where the swell's tile, the chop's and the sets' are, tiles the ship has
/// sailed and the waves run since the clock began, for waves of a weather's
/// lengths (`Weather::waves`).
fn travelled(waves: [f32; 4], sea: f64) -> [f64; 6] {
    let [_, _, long, short] = waves.map(f64::from);
    // In tiles of `tile` metres, turned by `angle`, `runs` of the speed of
    // deep-water waves of `length`.
    let of = |length: f64, angle: f64, tile: f64, runs: f64| {
        // The ship's way, and the waves'.
        let speed = (9.81 * length / std::f64::consts::TAU).sqrt() * sea * runs;
        let (s, c) = angle.sin_cos();
        let x = f64::from(WAY) * sea + speed * 0.3;
        let z = -speed;
        [(c * x + s * z) / tile, (-s * x + c * z) / tile]
    };
    // A tile is three waves long (`waves` in the uniforms); sets run at half
    // their waves' speed.
    let [a, b] = of(long, 0.0, 3.0 * long, 1.0);
    let [c, d] = of(short, 0.9, 3.0 * short, 1.0);
    let [e, f] = of(long, 0.0, 3.0 * long * f64::from(SETS), 0.5);
    [a, b, c, d, e, f]
}

impl Light {
    fn mix(&self, next: &Self, t: f32) -> Self {
        let to = |a: f32, b: f32| a + (b - a) * t;
        Self {
            zenith: mix3(self.zenith, next.zenith, t),
            horizon: mix3(self.horizon, next.horizon, t),
            glow: mix3(self.glow, next.glow, t),
            sun: mix3(self.sun, next.sun, t),
            moon: mix3(self.moon, next.moon, t),
            stars: to(self.stars, next.stars),
            day: to(self.day, next.day),
            cloud_shade: mix3(self.cloud_shade, next.cloud_shade, t),
            cloud_lit: mix3(self.cloud_lit, next.cloud_lit, t),
            disc: mix3(self.disc, next.disc, t),
            dusk: [0, 1, 2, 3].map(|i| to(self.dusk[i], next.dusk[i])),
        }
    }

    /// The day under a sun eclipsed by `dark`, 0 to 1: a deep blue dusk
    /// overhead, and a sunset's glow all round the horizon.
    fn eclipse(&mut self, dark: f32) {
        if dark <= 0.0 {
            return;
        }
        self.zenith = mix3(self.zenith, [0.008, 0.014, 0.04], dark);
        self.horizon = mix3(self.horizon, [0.30, 0.13, 0.055], dark);
        self.glow = scale3(self.glow, 1.0 - dark);
        // The corona's light, a full moon's, is left.
        self.sun = mix3(self.sun, [1.6, 1.7, 2.0], dark);
        self.cloud_lit = mix3(self.cloud_lit, [0.10, 0.07, 0.07], dark);
        self.cloud_shade = mix3(self.cloud_shade, [0.02, 0.02, 0.035], dark);
        self.disc = self.sun;
        self.day *= 1.0 - 0.95 * dark;
    }

    /// The sky with the sun at elevation `sun` and the moon at `moon`
    /// (radians) under `weather`, with `overcast` over it.
    fn new(sun: f32, moon: f32, weather: &Weather, overcast: f32) -> Self {
        let s = sun.sin();
        let day = smooth(-0.12, 0.2, s);
        // Twilight: the sun near the horizon, either side.
        let twilight = (-(s / 0.14).powi(2)).exp() * smooth(-0.2, -0.04, s);
        let night_zenith = [0.015, 0.023, 0.050];
        let night_horizon = [0.040, 0.053, 0.088];
        let mut zenith = mix3(night_zenith, [0.07, 0.18, 0.5], day);
        let mut horizon = mix3(night_horizon, [0.42, 0.56, 0.75], day);
        zenith = mix3(zenith, [0.05, 0.06, 0.16], twilight * 0.7);
        horizon = mix3(horizon, [0.50, 0.24, 0.17], twilight * 0.85);
        // The moon lights the night a little.
        let moonlit = smooth(-0.05, 0.3, moon.sin()) * (1.0 - day);
        zenith = mix3(zenith, [0.029, 0.047, 0.100], moonlit * 0.6);
        horizon = mix3(horizon, [0.074, 0.096, 0.150], moonlit * 0.6);
        let low = 1.0 - smooth(0.0, 0.35, s);
        let mut glow = mix3([0.4, 0.36, 0.3], [1.0, 0.45, 0.16], low);
        glow = scale3(glow, smooth(-0.15, 0.02, s) * (0.35 + 0.65 * low));
        let sun_colour = scale3(
            mix3([1.0, 0.32, 0.07], [1.0, 0.92, 0.82], smooth(0.0, 0.3, s)),
            (24.0 + 16.0 * smooth(0.0, 0.3, s)) * smooth(-0.02, 0.02, s),
        );
        let moon_colour = [0.55, 0.57, 0.6];
        let mut cloud_lit = mix3([0.16, 0.185, 0.235], [0.95, 0.93, 0.9], day);
        cloud_lit = mix3(
            cloud_lit,
            [0.90, 0.38, 0.19],
            twilight * 0.9 + low * day * 0.4,
        );
        let mut cloud_shade = mix3([0.045, 0.057, 0.084], [0.42, 0.47, 0.56], day);
        cloud_shade = mix3(cloud_shade, [0.16, 0.11, 0.18], twilight * 0.8);
        // Cloud over everything: greyer, darker, the sun's glow damped.
        // By night, dark enough, it glows a little instead.
        let o = overcast;
        let night = 1.0 - day;
        if o > 0.0 {
            let dims = |by: f32| by + (1.3 - by) * night;
            zenith = mix3(zenith, scale3(grey(horizon), dims(0.75)), o);
            horizon = mix3(horizon, scale3(grey(horizon), dims(0.8)), o);
            glow = scale3(glow, 1.0 - 0.85 * o);
            cloud_lit = mix3(cloud_lit, scale3(grey(cloud_lit), dims(0.6)), o);
            cloud_shade = mix3(cloud_shade, scale3(grey(cloud_shade), dims(0.55)), o);
        }
        horizon = [0, 1, 2]
            .map(|i| horizon[i] * (weather.haze[i] + (1.0 - weather.haze[i]) * 0.75 * night));
        Self {
            zenith,
            horizon,
            glow,
            sun: sun_colour,
            moon: moon_colour,
            stars: 1.0 - smooth(-0.2, -0.02, s),
            day,
            cloud_shade,
            cloud_lit,
            // White hot by day; low, its light comes through so much air that
            // it is gold, then red, and gone as it is under the sea.
            disc: scale3(
                mix3([1.0, 0.24, 0.015], [1.0, 0.92, 0.82], smooth(0.02, 0.3, s)),
                (2.8 + 37.2 * smooth(0.05, 0.3, s)) * smooth(-0.06, -0.045, s),
            ),
            dusk: [0.0; 4],
        }
    }

    /// The sunrise or the sunset with the sun at elevation `sun`, under
    /// `overcast`, as `dice` have it: no two are of the same hue, and in some
    /// the sun's rays fan out over the sky.
    fn dusk(sun: f32, sets: bool, overcast: f32, dice: &mut Dice) -> [f32; 4] {
        let s = sun.sin();
        let much = smooth(0.20, 0.05, s) * smooth(-0.24, -0.10, s);
        let hue = dice.next();
        let rays = smooth(0.25, 0.7, dice.next()) * smooth(0.14, 0.02, s) * smooth(-0.13, -0.05, s);
        [
            much * smooth(0.85, 0.25, overcast),
            f32::from(u8::from(sets)),
            hue,
            rays,
        ]
    }
}

/// A step of the benchmark: what it shows, the voyage's clock at its start,
/// a sight to force, and whether the barometer is open over it.
struct Moment {
    label: String,
    at: f64,
    sight: Option<Sight>,
    panel: bool,
    /// Whether the ship has just arrived there, the glass hidden.
    fresh: bool,
}

/// The scene.
pub struct Porthole {
    lens: Lens,
    /// The pipelines `lens` was made with, and the one the frame is drawn
    /// with.
    pipelines: Vec<Pipeline>,
    /// What the lens draws each with.
    drawn_with: Vec<Vec<(Over, usize)>>,
    pipeline: usize,
    /// Frames that wanted a pipeline that was not made (drawn with the
    /// first instead).
    unmade: u32,
    /// The benchmark's steps, for which visit; whether the one it is at
    /// has the barometer open.
    steps: Option<(u64, Vec<Moment>)>,
    panel: bool,
    /// The sights of the stop shown, for which visit and stop; a sight to
    /// show instead (previews, the benchmark); the frame's shapes' ranges by
    /// kind; the log, and which sights are in it.
    planned: Vec<Planned>,
    /// The coast on the stop's horizon, planned with them.
    coast: Option<Coast>,
    planned_for: Option<Stop>,
    forced: Option<Sight>,
    drawn: Vec<(usize, std::ops::Range<u32>)>,
    log: Vec<(String, String)>,
    logged: Vec<(i64, Sight)>,
    /// What a long press shows: when each weather next comes, and the
    /// logbook of the stops and the sights; how many stops ahead each
    /// weather is (none past [`AHEAD`]).
    barometer: Barometer,
    ahead: Vec<Option<i64>>,

    /// The visit's seed, and what to add to the app's clock for the
    /// voyage's (where its day starts, and what swipes have run it on).
    seed: Option<u64>,
    shift: f64,
    /// How many stops on the barometer ordered, not yet taken up by a frame.
    pending: i32,
    /// How time runs, and by how much it has been run on: the sea, the rain
    /// and all else that keeps its pace go by the clock less that.
    passage: Passage,
    skipped: f64,
    /// The stop shown and its condition; its sky, as far as it is drawn.
    stop: i64,
    condition: Condition,
    sky: Option<Sky>,
    /// What the heavens may be drawn with, in the order of the lens's variants.
    skies: Vec<Heaven>,
    /// The clouds baked in each of the strips, and how many columns of them.
    strips: [Option<(Clouded, u32)>; 2],
    /// The stop the ship arrived at at once, while it is there; the one beside
    /// it whose weather shows too, and the one to bake the clouds of next.
    arrived: Option<i64>,
    beside: Option<i64>,
    soon: i64,
    /// How many whole tiles the next weather's waves are behind, for the change
    /// of stop under way: so that theirs come to lie on them the short way.
    behind: Option<(i64, [f64; 6])>,
    /// How much of its snow falls.
    falls: f32,
    /// The voyage's clock and course, for the HUD.
    clock: f64,
    course: f32,
    origin: [f32; 2],
    glass: Glass,
    /// The settings the frame is drawn by: the page's, but for the benchmark,
    /// which is always of the same voyage; and the hours of the stops by them.
    settings: Settings,
    hours: Hours,
    /// Whether the stop's sights are to be planned again, for other settings.
    replan: bool,
}

/// What is made ready for a stop is made for: the visit, the stop, and the
/// time of day, season and weather set, which give it another hour and weather.
type Stop = (u64, i64, HoursBy);

/// A stop's clouds, as they are baked: all of it told by the stop.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Clouded {
    of: Stop,
    clouds: Clouds,
    seed: [f32; 3],
    /// How fast they drift to the right, radians a second, and how far they
    /// have at the strip's middle.
    speed: f32,
    at: f32,
    /// The thunderhead's bearing among them.
    tower: f32,
    /// Where the light on them comes from, by their bearings.
    sun: [f32; 4],
}

impl Clouded {
    /// How far the strip's middle has drifted from the view's, `into` the stop.
    fn drifted(&self, into: f32) -> f32 {
        self.speed * into - self.at
    }
}

/// The heavens, as far as they are drawn ahead of the frames.
struct Sky {
    of: Stop,
    /// How many slices of the heavens are drawn: [`SLICES`] and on, all of
    /// them, and the next to draw again is that less [`SLICES`].
    heavens: u32,
    /// How often they were all drawn again: each time but a part of the coast.
    rounds: u32,
    /// The voyage's clock at the last of them.
    clock: f64,
}

impl Porthole {
    pub fn new(gpu: &Graphics) -> Result<Self> {
        let pipelines = Pipeline::all();
        // Each part of a frame once, however many share it.
        let mut overlays: Vec<(Over, Pipeline)> = Vec::new();
        fn once<T: PartialEq>(list: &mut Vec<T>, p: T) -> usize {
            list.iter().position(|q| *q == p).unwrap_or_else(|| {
                list.push(p);
                list.len() - 1
            })
        }
        let drawn_with: Vec<Vec<(Over, usize)>> = pipelines
            .iter()
            .map(|p| {
                p.over()
                    .into_iter()
                    .map(|o| (o.0, once(&mut overlays, o)))
                    .collect()
            })
            .collect();
        let skies = Heaven::all();
        let heavens: Vec<_> = skies.iter().map(|h| h.constants()).collect();
        let heavens: Vec<&[(&str, f64)]> = heavens.iter().map(|c| &c[..]).collect();
        let overlays: Vec<_> = overlays
            .iter()
            .map(|(what, p)| {
                let zone = match what {
                    Over::Far => 1.0,
                    Over::Middle => 2.0,
                    Over::Near => 3.0,
                    _ => 0.0,
                };
                let mut constants = p.constants().to_vec();
                constants.push(("ZONE", zone));
                (*what, p, constants)
            })
            .collect();
        let overlays: Vec<_> = overlays
            .iter()
            .map(|(what, p, constants)| {
                let (vertex, entry) = match what {
                    Over::Far | Over::Middle | Over::Near => ("vs_sea", "fs_sea"),
                    Over::Sky => ("vs_sky", "fs_sky"),
                    Over::Stars => ("vs_star", "fs_star"),
                    Over::Corners => ("vs_corners", "fs_corners"),
                    Over::Soft => ("vs_soft", "fs_soft"),
                    Over::Rim => ("vs_rim", "fs_rim"),
                    Over::Bolts => ("vs_bolt", "fs_bolt"),
                    Over::Swell => ("vs_swell", "fs_swell"),
                    Over::Rain => ("vs_rain", "fs_rain"),
                    Over::Drops => ("vs_drop", "fs_drop"),
                    Over::Mist => ("vs_mist", "fs_mist"),
                    Over::Under => ("vs_wave_under", "fs_wave_under"),
                    Over::Spray => ("vs_wave_spray", "fs_wave_spray"),
                    Over::Film => ("vs_wave_film", "fs_wave_film"),
                    Over::Flakes => ("vs_flake", "fs_flake"),
                };
                crate::lens::Overlay {
                    vertex,
                    entry,
                    // A drop redoes the frame it bends, but for its trail in a
                    // hurricane.
                    blend: !matches!(
                        what,
                        Over::Far
                            | Over::Middle
                            | Over::Near
                            | Over::Sky
                            | Over::Swell
                            | Over::Corners
                    ),
                    hides: p
                        .condition
                        .towering()
                        .then_some(matches!(what, Over::Swell | Over::Corners)),
                    constants,
                }
            })
            .collect();
        let lens = Lens::new(
            gpu,
            "Porthole",
            SHADER,
            std::mem::size_of::<Params>() as u64,
            &[],
            Some(crate::lens::Baking {
                size: BAKE,
                parts: &[
                    ("fs_bake_clouds", [0, STRIPS[0], BAKE[0], 512]),
                    ("fs_bake_waves", [0, 512, 256, 256]),
                    ("fs_bake_moon", [256, 512, 128, 128]),
                    ("fs_bake_galaxy", [0, 768, 1024, 512]),
                    ("fs_bake_mist", [512, 512, 256, 256]),
                    // Where the clouds are baked, from it, after it.
                    ("fs_bake_puffs", PUFFS),
                    ("fs_bake_rock", [768, 512, 256, 256]),
                    ("fs_bake_clouds", [0, STRIPS[1], BAKE[0], 512]),
                    ("fs_bake_land", [0, 1792, 512, 512]),
                ],
                // The waves, less the copies round their edge.
                tile: Some((1, [1, 513, 254, 254])),
                source: Some((5, PUFFS)),
                beside: Some([QUICKLY, 512]),
            }),
            Some(crate::lens::Layering {
                kinds: &sights::KINDS,
                soft: Some((&sights::SOFT, sights::Kind::Soft as usize)),
                heights: &sights::HEIGHTS,
            }),
            Some(crate::lens::Ahead {
                entry: "fs_heavens",
                variants: &heavens,
                size: HEAVENS,
                slices: SLICES,
                rows: COAST_ROWS,
                below: &sights::COASTS,
            }),
            &overlays,
        );
        Ok(Self {
            lens,
            pipeline: 0,
            unmade: 0,
            steps: None,
            panel: false,
            planned: Vec::new(),
            coast: None,
            planned_for: None,
            forced: None,
            drawn: Vec::new(),
            log: Vec::new(),
            logged: Vec::new(),
            barometer: Barometer::default(),
            ahead: Vec::new(),
            pipelines,
            drawn_with,
            skies,
            seed: None,
            shift: 0.0,
            pending: 0,
            passage: Passage::none(),
            skipped: 0.0,
            stop: 0,
            condition: Condition::CalmDawn,
            sky: None,
            strips: [None; 2],
            arrived: None,
            beside: None,
            soon: 0,
            behind: None,
            falls: 0.0,
            clock: 0.0,
            course: 0.0,
            origin: [0.0; 2],
            glass: Glass::default(),
            settings: Settings::default(),
            hours: Hours::default(),
            replan: false,
        })
    }

    /// The clouds of stop `stop`: one of the kinds its weather has.
    fn clouds_of(seed: u64, stop: i64, hours: Hours) -> Clouds {
        let kinds = Self::condition_in(seed, stop, hours).weather().clouds;
        let mut dice = Dice::new(seed ^ (stop as u64).wrapping_mul(0xa076_1d64_78bd_642f));
        kinds[(dice.next() * kinds.len() as f32) as usize % kinds.len()]
    }

    /// The condition of stop `stop` when the stops have the hours `hours`:
    /// on the voyage's own, [`Self::condition_of`]; at an hour that stands,
    /// those that suit it and the season, each once before any again, in a new
    /// order every round; or the one set for all of them.
    fn condition_in(seed: u64, stop: i64, hours: Hours) -> Condition {
        if let Some(weather) = hours.weather() {
            return weather;
        }
        if !hours.stands() {
            return Self::condition_under(seed, stop, hours);
        }
        let day = (DAY / HOLD) as i64;
        let pool_at = |stop: i64| -> Vec<Condition> {
            let part = part_of_day(middle_of(hours.of(stop)));
            let season = hours.season(seed, stop);
            let all = WEATHERS.iter().map(|w| w.condition);
            all.filter(|c| c.comes(season, part)).collect()
        };
        let pool = pool_at(stop);
        let n = pool.len() as i64;
        // The rounds begin anew with a season, which has other weathers.
        let begins = if hours.turns() {
            stop.div_euclid(day) * day
        } else {
            0
        };
        // What the last season ended with is not what this one begins with.
        let before = |ends: i64| Self::condition_in(seed, ends, hours);
        if n < 3 {
            // By turns; from the other one if need be.
            let turn = |stop: i64| pool[stop.rem_euclid(n) as usize];
            let again = hours.turns()
                && pool_at(begins - 1).len() >= 3
                && before(begins - 1) == turn(begins);
            return turn(stop + i64::from(again));
        }
        let (round, at) = ((stop - begins).div_euclid(n), (stop - begins).rem_euclid(n));
        let shuffled = |round: i64| {
            let round = (begins + round) as u64;
            Dice::new(seed ^ round.wrapping_mul(0x2545_f491_4f6c_dd1d)).order(pool.len())
        };
        let mut order = shuffled(round);
        // Never the round before's last first: its last is not moved by this.
        let again = if hours.turns() && round == 0 {
            at < 2 && before(begins - 1) == pool[order[0]]
        } else {
            shuffled(round - 1).last() == order.first()
        };
        if again {
            order.swap(0, 1);
        }
        pool[order[at as usize]]
    }

    /// The condition of stop `stop` on a voyage left to itself.
    fn condition_of(seed: u64, stop: i64) -> Condition {
        Self::condition_under(seed, stop, Hours::default())
    }

    /// The condition of stop `stop` on the voyage's own time, in the seasons of
    /// `hours`: one that suits the hour at its middle and the season,
    /// never the one before it. Each day's are worked out from its first
    /// stop on, which is only kept from the dice's choice for the stop
    /// before it; the last stop of the day keeps from the next day's first.
    fn condition_under(seed: u64, stop: i64, hours: Hours) -> Condition {
        let choose =
            |stop, not: &[Condition]| Self::choose(seed, stop, hours.season(seed, stop), not);
        let stops = (DAY / HOLD) as i64;
        let first = stop.div_euclid(stops) * stops;
        let opening = |first: i64| {
            let before = choose(first - 1, &[]);
            choose(first, &[before])
        };
        let mut c = opening(first);
        for k in first + 1..=stop {
            c = if k == first + stops - 1 {
                choose(k, &[c, opening(first + stops)])
            } else {
                choose(k, &[c])
            };
        }
        c
    }

    /// The dice's choice of weather for stop `stop` of those that suit its
    /// hour and `season`, keeping from `not` where there are others.
    fn choose(seed: u64, stop: i64, season: Season, not: &[Condition]) -> Condition {
        let part = part_of_day(middle_of(stop));
        let all = WEATHERS.iter().map(|w| w.condition);
        let suits = all.filter(|c| c.comes(season, part));
        let fresh: Vec<Condition> = suits.clone().filter(|c| !not.contains(c)).collect();
        let pool = if fresh.is_empty() {
            suits.collect()
        } else {
            fresh
        };
        let mut dice = Dice::new(seed ^ (stop as u64).wrapping_mul(0x2545_f491_4f6c_dd1d));
        pool[((dice.next() * pool.len() as f32) as usize).min(pool.len() - 1)]
    }

    /// The voyage's `clock` reads so: the weather there and either side.
    /// `arrived` is the stop the ship arrived at at once, if it did.
    fn near(seed: u64, clock: f64, hours: Hours, arrived: Option<i64>) -> Near {
        let stop = (clock / HOLD).floor() as i64;
        let of = |k: i64| Self::condition_in(seed, stop + k, hours);
        Near {
            was: of(-1),
            now: of(0),
            next: of(1),
            into: (clock - stop as f64 * HOLD) as f32,
            fresh: arrived == Some(stop),
        }
    }

    /// The clouds of stop `stop`, and the dice that were thrown for them, which
    /// the rest of its sky is thrown with.
    fn clouded(of: Stop, hours: Hours) -> (Clouded, Dice) {
        let (seed, stop, _) = of;
        let condition = Self::condition_in(seed, stop, hours);
        let mut dice = Dice::new(seed ^ (stop as u64).wrapping_mul(0x9e37_79b9));
        let cloud_seed = [
            dice.range(0.0, 60.0),
            dice.range(0.0, 60.0),
            dice.range(0.0, 1.0),
        ];
        // They drift right with the wind, from the strip's one end to its
        // other, so it lasts the stop and the change of weather either side.
        let speed = 0.0008 + 0.00035 * f32::from(condition.weather().force);
        // They are lit once a stop, from where the light is in its middle.
        let then = middle_of(hours.of(stop));
        let (bearing, elevation) = match sun_at(then) {
            (_, low) if low <= -0.08 && condition != Condition::StarryNight => moon_at(then),
            sun => sun,
        };
        let [x, y, z] = direction(bearing - speed * 0.5 * HOLD as f32, elevation);
        let tower = if condition == Condition::Thunderhead {
            dice.range(-0.45, 0.45)
        } else {
            0.0
        };
        let clouded = Clouded {
            of,
            clouds: Self::clouds_of(seed, stop, hours),
            seed: cloud_seed,
            speed,
            at: 0.9 * DRIFT - speed * TURN,
            tower,
            sun: [x, y, z, 0.0],
        };
        (clouded, dice)
    }

    /// The strip that stop `stop`'s clouds are baked in.
    fn strip_of(stop: i64) -> usize {
        stop.rem_euclid(2) as usize
    }

    /// How many columns of stop `of`'s clouds are baked.
    fn baked(&self, of: Stop) -> u32 {
        self.strips[Self::strip_of(of.1)]
            .filter(|(clouded, _)| clouded.of == of)
            .map_or(0, |(_, columns)| columns)
    }

    /// Bake `columns` more of stop `of`'s clouds, by the frame's `params`.
    fn bake_clouds(&mut self, gpu: &Graphics, params: &Params, of: Stop, columns: u32) {
        let done = self.baked(of);
        if done == BAKE[0] {
            return;
        }
        let _bake = tracing::trace_span!("porthole bake").entered();
        let strip = Self::strip_of(of.1);
        let clouded = match self.strips[strip] {
            Some((clouded, _)) if clouded.of == of => clouded,
            _ => Self::clouded(of, self.hours).0,
        };
        let to = (done + columns).min(BAKE[0]);
        let part = [0, 7][strip];
        let [x, y, w] = clouded.seed;
        let mut with = Params {
            bake: [-clouded.at, clouded.clouds as u32 as f32, 0.0, 0.0],
            bake_seed: [x, y, clouded.tower, w],
            cloud_sun: clouded.sun,
            ..*params
        };
        if to - done > QUICKLY {
            with.bake[2] = STRIPS[strip] as f32;
            with.scene_look[0] = 0.0;
            self.lens
                .bake_slices(gpu, bytemuck::bytes_of(&with), part, done..to, BAKE[0]);
        } else {
            with.scene_look[0] = done as f32;
            self.lens
                .bake_beside(gpu, bytemuck::bytes_of(&with), part, done, to - done);
        }
        self.strips[strip] = Some((clouded, to));
    }

    /// Draw `params` into `frame`, baking the clouds it shows first if they are
    /// not yet, and some of the next stop's after it; a slice of the heavens a
    /// frame, all of them if they are another stop's.
    fn draw(&mut self, gpu: &Graphics, params: &mut Params, frame: usize) -> Result<()> {
        let seed = self.seed.unwrap_or(0);
        let hidden = params.mist[3] >= 1.0;
        let first = self.sky.is_none();
        let by = self.settings.hours_by();
        let of = (seed, self.stop, by);
        if first {
            // The wave tile, the moon's face, the mist's billows, what clouds
            // are made of, rock, land and the Milky Way, which never change, the
            // first time. (What clouds are made of lies where they are baked.)
            for part in [1, 2, 4, 5, 6, 8] {
                self.lens.bake(gpu, bytemuck::bytes_of(params), part);
            }
            // The Milky Way is dear to bake, so kept on disk.
            self.lens
                .bake_kept(gpu, bytemuck::bytes_of(params), 3, galaxy_file().as_deref());
        }
        let columns = if hidden && !first { QUICKLY } else { BAKE[0] };
        self.bake_clouds(gpu, params, of, columns);
        if let Some(beside) = self.beside {
            self.bake_clouds(gpu, params, (seed, beside, by), BAKE[0]);
        }
        let clouds = self.baked(of);
        let mut sky = self.sky.take().filter(|s| s.of == of).unwrap_or(Sky {
            of,
            heavens: 0,
            rounds: 0,
            clock: self.clock,
        });
        // (Not while the strip they go in still shows the last stop's.)
        if !hidden && sky.heavens >= SLICES && self.beside.is_none() {
            let soon = (seed, self.soon, by);
            let columns = if self.passage.under_way() {
                QUICKLY
            } else {
                // Done well before the change, late in the stop as it may be,
                // at as few as 30 frames a second.
                let left = (self.stop + 1) as f64 * HOLD - f64::from(TURN) - self.clock;
                let frames = (left * 30.0).max(1.0) as u32;
                (BAKE[0] - self.baked(soon))
                    .div_ceil(frames)
                    .clamp(SLOWLY, QUICKLY)
            };
            self.bake_clouds(gpu, params, soon, columns);
        }
        // The next slice of the heavens; all of them if some are not drawn
        // yet for this sky, or were too long ago, and show.
        // While time runs fast they still keep up, a slice a frame.
        let on = self.clock - sky.clock;
        if !(0.0..0.25).contains(&on) && !self.passage.under_way() {
            sky.heavens = 0;
        }
        sky.clock = self.clock;
        let drawn = sky.heavens;
        let slice = if drawn >= SLICES {
            Some(Some(drawn % SLICES))
        } else if !hidden || first {
            Some(None)
        } else {
            // Once the clouds it shows are baked, and the next slice's, of
            // which it reads the first column.
            let shown = (drawn + 1) * BAKE[0] / SLICES + 1;
            (clouds >= shown.min(BAKE[0])).then_some(Some(drawn))
        };
        // The coast changes slowly: once it is there, a part of it a round.
        let parts = match self.coast {
            Some(coast)
                if drawn >= SLICES && !self.passage.under_way() && self.beside.is_none() =>
            {
                coast.parts()
            }
            _ => 1,
        };
        let part = (sky.rounds % parts, parts);
        if slice == Some(Some(SLICES - 1)) {
            sky.rounds = sky.rounds.wrapping_add(1);
        }
        sky.heavens = match slice {
            Some(None) => SLICES,
            Some(Some(k)) if k + 1 == SLICES => SLICES,
            Some(Some(_)) => drawn + 1,
            None => drawn,
        };
        self.sky = Some(sky);
        // The coast below them, which its shape tells the look of.
        let coast = self.drawn.iter().find(|(k, _)| *k == Kind::Coast as usize);
        let below = coast.and(self.coast).map(|c| c as usize);
        params.strip[3] = coast.map_or(0.0, |(_, range)| range.start as f32);
        let from = slice.flatten().unwrap_or(0) * (HEAVENS[0] / SLICES);
        params.scene_look[0] = from as f32;
        let with = &self.drawn_with[self.pipeline];
        let drops = self.glass.drops.len().min(params.drops.len()) as u32;
        // The brightest first, those that are none last.
        let bolts = params.bolts.chunks(2).filter(|b| b[1][1] > 0.0).count() as u32;
        let over: Vec<(usize, u32)> = with
            .iter()
            .filter(|(what, _)| match what {
                // Nothing shows behind what hides an arrival.
                Over::Far
                | Over::Middle
                | Over::Near
                | Over::Corners
                | Over::Swell
                | Over::Sky
                | Over::Stars
                | Over::Soft
                | Over::Bolts
                | Over::Rain
                | Over::Flakes
                | Over::Drops
                    if hidden =>
                {
                    false
                }
                Over::Rain => params.rain[0] > 0.0,
                Over::Stars => params.zenith[3] > 0.0,
                Over::Soft => params.soft[1] < params.soft[3],
                Over::Mist => params.wave[1] == 0.0,
                Over::Under => params.green[0] > SHOWS,
                // (As the spray goes, `goes` in the shader.)
                Over::Spray => params.green[0] > SHOWS && params.wave[2] * 3.0 < 1.0,
                Over::Film => params.green[0] > SHOWS && params.wave[2] > 0.0,
                _ => true,
            })
            .map(|(what, at)| match what {
                Over::Bolts => (*at, bolts * PIECES),
                Over::Swell => (*at, PATCHES),
                Over::Stars => (*at, STARS),
                Over::Soft => (*at, 1),
                Over::Rain => (*at, STREAKS),
                Over::Flakes => (*at, (FLAKES as f32 * self.falls) as u32),
                Over::Drops => (*at, drops),
                Over::Far | Over::Middle | Over::Near | Over::Sky => (*at, PART),
                Over::Corners | Over::Mist | Over::Under | Over::Spray | Over::Film | Over::Rim => {
                    (*at, RING)
                }
            })
            .collect();
        let beside = self
            .beside
            .map(|stop| Self::condition_in(seed, stop, self.hours));
        let heaven = Heaven::of(
            self.condition,
            Self::strip_of(self.stop),
            beside,
            params.dusk[0] > 0.0,
        );
        let shot = crate::lens::Shot {
            variant: None,
            shapes: if hidden { &[] } else { &self.drawn },
            ahead: slice.map(|slice| crate::lens::Drawing {
                variant: self
                    .skies
                    .iter()
                    .position(|h| *h == heaven)
                    .expect("every kind of sky has its pipeline"),
                slice,
                below,
                part: if slice.is_some() { part } else { (0, 1) },
            }),
            over: &over,
            band: Some([params.layer[0] as u32, params.layer[1] as u32]),
        };
        self.lens
            .render_shot(gpu, bytemuck::bytes_of(params), frame, shot)
    }

    /// How fast time may run at the voyage's `clock`, for the clouds of the stop
    /// it runs to to be baked before they show; as usual until this stop's sky
    /// is there.
    fn time_for_sky(&self, seed: u64, clock: f64) -> f64 {
        let stop = (clock / HOLD).floor() as i64;
        let into = clock - stop as f64 * HOLD;
        let by = self.settings.hours_by();
        let Some(sky) = &self.sky else {
            return f64::INFINITY;
        };
        if sky.of != (seed, stop, by) || sky.heavens < SLICES {
            return if self.arrived == Some(stop) {
                1.0
            } else {
                f64::INFINITY
            };
        }
        let way = self.passage.way();
        let to_go = BAKE[0] - self.baked((seed, stop + way, by));
        let turn = f64::from(TURN);
        let (gone, left) = if way > 0 {
            (into, HOLD - turn - into)
        } else {
            (HOLD - into, into - turn)
        };
        // Not while its strip still shows the stop on the other side.
        if to_go == 0 || gone < turn || left <= 0.0 {
            return f64::INFINITY;
        }
        (left / (f64::from(to_go.div_ceil(QUICKLY)) / 60.0 + 0.05)).max(1.0)
    }

    /// How far through the day the sky is, and how steadily it goes on: where
    /// the next stop has another hour than the one after this it runs on to
    /// that, fast, and its lights are out (0) at the change itself.
    fn hour(hours: Hours, stop: i64, near: &Near) -> (f32, f32) {
        let into = f64::from(near.into);
        let here = hours.sky(stop, into);
        let wrapped = |f: f64| f.rem_euclid(1.0) as f32;
        let Some((side, over)) = near.turning() else {
            return (wrapped(here), 1.0);
        };
        let there = hours.sky(stop + side, into - side as f64 * HOLD);
        // The shorter way from the earlier stop's to the later's.
        let way = side as f64;
        let off = way * ((way * (there - here) + 0.5).rem_euclid(1.0) - 0.5);
        if off.abs() < 1e-3 {
            return (wrapped(here), 1.0);
        }
        // From the change, either side.
        let apart = near.into.min(near.left());
        let much = smooth(0.0, 1.0, if side > 0 { over } else { 1.0 - over });
        (
            wrapped(here + off * f64::from(much)),
            smooth(0.3, 6.0, apart),
        )
    }

    /// The uniforms for `seconds` into the visit with `seed`.
    fn params(&mut self, seconds: f64, seed: u64) -> Params {
        if self.seed != Some(seed) {
            self.seed = Some(seed);
            let mut dice = Dice::new(seed ^ 0x7017_401e);
            // The voyage begins with some stop of the day, wherever it is.
            let first = (dice.next() * (DAY / HOLD) as f32) as i64;
            self.shift = first as f64 * HOLD - seconds;
            self.arrived = Some(first);
            self.behind = None;
            self.pending = 0;
            self.passage = Passage::none();
            self.skipped = 0.0;
            // Its stops are numbered anew, so what hour they have is too.
            self.hours = self.settings.hours();
            self.course = dice.range(0.0, 360.0);
            self.origin = [dice.range(-35.0, 35.0), dice.range(-170.0, 170.0)];
        }
        if self.pending != 0 {
            // The barometer's order: on to the start of that stop.
            let clock = seconds + self.shift;
            let stop = (clock / HOLD).floor() as i64 + self.pending as i64;
            self.shift = stop as f64 * HOLD - seconds;
            self.arrived = Some(stop);
            self.pending = 0;
            self.passage = Passage::none();
        }
        let clock = seconds + self.shift;
        let on = self
            .passage
            .advance(seconds, clock, self.time_for_sky(seed, clock));
        self.shift += on;
        self.skipped += on;
        let clock = clock + on;
        self.clock = clock;
        // What keeps its pace however time runs.
        let skipped = self.skipped;
        let sea = clock - skipped;
        let stop = (clock / HOLD).floor() as i64;
        if self.stop != stop {
            // Before the stop is charted, so the forecast holds all through it.
            self.hours.follow(stop);
        }
        self.stop = stop;
        let hours = self.hours;
        if self.arrived != Some(stop) {
            self.arrived = None;
        }
        let near = Self::near(seed, clock, hours, self.arrived);
        let (condition, into, left) = (near.now, near.into, near.left());
        self.condition = condition;
        let weather = condition.weather();
        let turning = near.turning();
        self.beside = turning.map(|(side, _)| stop + side);
        self.soon = stop + self.passage.way();
        let (f, steady) = Self::hour(hours, stop, &near);

        let (sun_bearing, sun_elevation) = sun_at(f);
        let (moon_bearing, moon_elevation) = moon_at(f);
        let sun = direction(sun_bearing, sun_elevation);
        // A starry night has no moon: down, lighting nothing.
        let moon_up = |condition| {
            if condition == Condition::StarryNight {
                -0.5
            } else {
                moon_elevation
            }
        };
        let moon = direction(moon_bearing, moon_up(condition));
        let (rain, slant) = near.rain();
        // What the weather makes of it all, and the next one's as it turns.
        let t = sea as f32;
        let great_seas = |condition: Condition| {
            condition
                .towering()
                .then(|| Ride::at(sea, self.settings.showings.seas()))
        };
        let ride = great_seas(condition);
        let sets = (0.4..0.87).contains(&f);
        let air = |stop: i64, condition: Condition, into: f32| {
            let weather = condition.weather();
            // A squall comes in over the stop: the cloud closing, the rain
            // starting, and passing on at its end.
            let overcast = if condition == Condition::Squall {
                weather.overcast * (0.45 + 0.55 * smooth(5.0, 35.0, into))
            } else {
                weather.overcast
            };
            let moon = moon_up(condition);
            let mut light = Light::new(sun_elevation, moon, weather, overcast);
            let mut dice = Dice::new(seed ^ (stop as u64).wrapping_mul(0xd05c_5e75_ca1e_d0c5));
            let fog = condition == Condition::Fog;
            let under = if fog { 0.0 } else { overcast };
            light.dusk = Light::dusk(sun_elevation, sets, under, &mut dice);
            if fog {
                // It glows with it, all of it.
                light.dusk[0] *= 0.6;
                light.dusk[3] = 0.0;
            }
            let (glint, strength) = if sun_elevation > -0.03 {
                (light.sun, 0.05)
            } else {
                (light.moon, 0.6 * smooth(-0.05, 0.2, moon.sin()))
            };
            // (No light comes so sharp through fog.)
            let clear = if condition == Condition::Fog {
                0.0
            } else {
                1.0 - overcast
            };
            // The ship's motion: a roll that lifts and drops the horizon, and
            // a little pitch that tilts it, each two swells beating.
            let roll = weather.roll.to_radians();
            let w = std::f32::consts::TAU / weather.period;
            let lift = roll * (0.8 * (t * w).sin() + 0.2 * (t * w * 1.37 + 1.0).sin());
            let lean = if condition == near.now {
                ride.as_ref().map(|r| r.lean)
            } else {
                great_seas(condition).map(|r| r.lean)
            };
            let veiled = weather.rain > 0.0 || condition == Condition::Snow;
            let fog = condition == Condition::Fog;
            Air {
                overcast,
                water: weather.water,
                sees: weather.visibility.ln(),
                smooth: weather.smooth.ln(),
                waves: weather.waves,
                // (Past the reach of any wave where none break.)
                breaking: if condition.breaks() {
                    weather.breaking.min(1.6)
                } else {
                    2.5
                },
                heave: if condition.heaves() {
                    0.0024 * (f32::from(weather.force) - 3.0).max(0.0)
                } else {
                    0.0
                },
                glint: scale3(glint, strength * clear * clear),
                // The view looks a little up from level, so the sky has the
                // most.
                pitch: 0.1 + lean.unwrap_or(lift),
                tilt: 0.25 * roll * (t * w * 0.71 + 2.0).sin(),
                veil: if veiled { 3.0 } else { 1.0 },
                banks: if fog { 1.0 } else { 0.0 },
                light,
            }
        };
        let mut now = air(stop, condition, into);
        let mut tiles = travelled(weather.waves, sea);
        // How far the next weather's sky has come, and how soft its edge is.
        let mut front = [0.0, 1.0];
        // The sea, the next one's, and how far that has come.
        let mut seas = [now.sea(); 2];
        let mut come = 0.0;
        match turning {
            None => self.behind = None,
            Some((side, over)) => {
                let beside = if side > 0 { near.next } else { near.was };
                let there = air(stop + side, beside, into - side as f32 * HOLD as f32);
                let theirs = travelled(beside.weather().waves, sea);
                let forward = side > 0;
                let sea_clock = sea;
                let (from, to) = if forward {
                    (&now, &there)
                } else {
                    (&there, &now)
                };
                // The sea is slower to get up than the sky to change, and
                // slowest to lie down again.
                let slow = if to.waves[0] > from.waves[0] {
                    1.2
                } else {
                    1.6
                };
                let (air, sea) = (smooth(0.0, 1.0, over), smooth(0.0, 1.0, over.powf(slow)));
                // Heavy weather has an edge; fair weather melts into fair.
                let edge = weather.overcast - beside.weather().overcast;
                let soft = if edge.abs() > 0.3 { 0.4 } else { 1.6 };
                // At an even pace, for all of the change to show.
                front = [(over / 0.97).min(1.0), soft];
                let (first, then) = if forward {
                    (tiles, theirs)
                } else {
                    (theirs, tiles)
                };
                // The waves of the two lie on each other but for so many whole
                // tiles, as they are in the middle of the change.
                let change = stop + i64::from(forward);
                let behind = match self.behind {
                    Some((of, behind)) if of == change => behind,
                    _ => {
                        let middle = sea_clock + change as f64 * HOLD - clock;
                        let [one, other] = [weather, beside.weather()]
                            .map(|weather| travelled(weather.waves, middle));
                        let (first, then) = if forward { (one, other) } else { (other, one) };
                        std::array::from_fn(|i| (then[i] - first[i]).round())
                    }
                };
                self.behind = Some((change, behind));
                tiles = std::array::from_fn(|i| {
                    first[i] + (then[i] - behind[i] - first[i]) * f64::from(sea)
                });
                seas = [from.sea(), to.sea()];
                // A hurricane's break on its hills. The flat sea it grows from
                // has no more foam than the other's.
                let towers = [condition, beside].map(Condition::towering);
                if towers[usize::from(!forward)] {
                    seas[0][2] = seas[1][2];
                } else if towers[usize::from(forward)] {
                    seas[1][2] = seas[0][2];
                }
                come = over.powf(slow);
                let mut mixed = from.mix(to, air, sea);
                // There is a path of light on the sea from when the sky it
                // shines from is there.
                let (bearing, elevation) = if sun_elevation > -0.03 {
                    (sun_bearing, sun_elevation)
                } else {
                    (moon_bearing, moon_elevation)
                };
                let shines = sky_come(front, bearing, elevation.sin());
                mixed.glint = mix3(from.glint, to.glint, shines);
                now = mixed;
            }
        }
        let Air {
            mut light,
            overcast,
            pitch,
            tilt,
            ..
        } = now;
        let sunny = near.keeps(Condition::sunny);
        light.glow = scale3(light.glow, sunny);
        self.plan(seed, stop, f);
        let eclipse = self.planned.iter().map(|p| p.darkness(into - p.start, sun));
        let (dark, looms) = eclipse.fold((0.0f32, 0.0f32), |a, b| (a.0.max(b.0), a.1.max(b.1)));
        light.eclipse(dark);
        // The clouds are lit by the sun, or by the moon once it is dark.
        let (lamp, lamp_strength) = if sun_elevation > -0.08 {
            (sun, 1.0 - overcast)
        } else {
            (moon, 0.4 * (1.0 - overcast))
        };

        let ride = ride.map(|mut ride| {
            ride.settle(near.keeps(Condition::towering), into < left);
            ride
        });

        let (clouded, mut dice) = Self::clouded((seed, stop, self.settings.hours_by()), hours);
        // How far its strip has drifted, and how many of the strip's columns
        // on from there the one beside it is.
        let drift = clouded.drifted(into);
        let own = STRIPS[Self::strip_of(stop)] as f32;
        let strips = match turning {
            None => [own, 0.0, own, 0.0],
            Some((side, _)) => {
                let of = (seed, stop + side, self.settings.hours_by());
                let there = Self::clouded(of, hours).0;
                let off = drift - there.drifted(into - side as f32 * HOLD as f32);
                let other = STRIPS[Self::strip_of(stop + side)] as f32;
                let off = off / STRIP * BAKE[0] as f32;
                if side > 0 {
                    [own, 0.0, other, off]
                } else {
                    [other, off, own, 0.0]
                }
            }
        };

        let water = scale3(now.water, 0.24 + 0.76 * light.day);
        let water = mix3(water, scale3(light.horizon, 0.08), 0.3);
        // How thick the snow is, 0 to 1, as its flurries come and go.
        let flurry = {
            let of = |period: f32, at: f32| (t * std::f32::consts::TAU / period + at).sin();
            0.5 + 0.3 * of(31.0, 0.0) + 0.2 * of(13.0, 2.0)
        };
        let snowy = flurry * near.keeps(|c| c == Condition::Snow);
        let haze = 3.0 / now.sees.exp() * (1.0 + 2.0 * rain + 0.9 * snowy);
        self.glass.follow(sea, |at| {
            let clock = at + skipped;
            let begins = stop as f64 * HOLD;
            if (begins..begins + HOLD).contains(&clock) {
                let into = (clock - begins) as f32;
                Near { into, ..near }.rain()
            } else {
                Self::near(seed, clock, hours, None).rain()
            }
        });
        // Out of the rain the glass is dry.
        if weather.rain == 0.0 && turning.is_none() {
            self.glass.drops.clear();
        }

        let [_, _, long, short] = now.waves;
        let [bx, bz, cx, cz, sx, sz] = tiles.map(|t| t.rem_euclid(1.0) as f32);
        // None while time rushes by: it would strobe.
        let gale = if condition.lightning() && !self.passage.rushing() {
            let mut gale = Gale::at(
                into,
                &Dice::new(seed ^ (stop as u64).wrapping_mul(0x5851_f42d)),
                self.settings.showings.seas(),
                self.settings.showings.strikes(),
                condition == Condition::LightningStorm,
            );
            // Only a gale's seas come green over the glass.
            if !condition.gale() {
                gale.green = (-2.0, 0.0);
            }
            let green = gale.green.0.max(UNDER) - UNDER;
            if green > 0.0 {
                gale.green.0 = UNDER + green * smooth(0.0, 3.0, left);
            }
            // The first bolt and the last well clear of the change.
            if into < 6.0 || left < 4.0 {
                gale.bolts = [Bolt::default(); BOLTS];
                gale.flash = 0.0;
            }
            gale
        } else {
            Gale::none()
        };
        let gale = match &ride {
            Some(ride) => Gale {
                green: (ride.line, ride.since),
                ..gale
            },
            None => gale,
        };
        // What hides an arrival.
        let cover = Cover::between(near.was, condition);
        let covered = if near.fresh && into < MIST_OUT {
            cover.over(into)
        } else {
            0.0
        };
        let mist_colour = Self::mist_colour(&light);
        // The wave over the glass, that one or the gale's: its line, how
        // long since it came, how rough it is, and whether it runs off.
        let mut wave = (gale.green.0, gale.green.1, 1.0);
        let mut drains = ride
            .as_ref()
            .map_or_else(|| smooth(1.2, 1.9, gale.green.1), |r| r.drains);
        if let (Cover::Wave(rough), true) = (cover, covered > 0.0) {
            let line = UNDER + (OVER - UNDER) * covered;
            if line > wave.0 {
                // Counted from when a sea strikes.
                wave = (line, MIST_IN + into - 2.4, rough);
                drains = smooth(HIDDEN, HIDDEN + 0.8, into);
            }
        }
        // White with air as it strikes, clearing.
        let struck = 1.25 * wave.2 * (-0.55 * wave.1).exp();
        // It washes the drops off the glass under it.
        let level = wave.0;
        if level > UNDER {
            self.glass.drops.retain(|d| d.at[1] > level + 0.04);
        }
        let drops = self.glass.uniforms();
        let misted = covered > 0.0;
        let weathered = if cover == Cover::Weather {
            covered
        } else {
            0.0
        };
        // The stars fade in after the mist has gone; and the sky's lights are
        // out where one weather turns to another that has none, or to an hour
        // that has them elsewhere.
        let stars_through_mist = if near.fresh {
            smooth(MIST_OUT, MIST_OUT + 3.0, into)
        } else {
            1.0
        };
        let lights = (1.0 - overcast) * near.keeps(Condition::clear) * steady;
        // The pipeline: the condition's, with what of the sky is in view,
        // drops if there are any, and what the gale is doing.
        let (sun_shown, moon_shown, stars_shown) = Pipeline::sky(condition, f);
        let wanted = Pipeline {
            condition,
            sun: sun_shown,
            moon: moon_shown,
            stars: stars_shown && !misted,
            drops: weather.rain > 0.0 && !self.glass.drops.is_empty(),
            events: if gale.green.0 > SHOWS {
                2
            } else {
                u32::from(gale.bolts[0].bright + gale.flash > 0.0)
            },
            mist: misted,
            aurora: stars_shown && condition == Condition::HighLatitude,
            turning: turning.is_some(),
            rough: condition.roughens()
                && turning.is_some_and(|(side, _)| {
                    let beside = if side > 0 { near.next } else { near.was };
                    beside.is_rough()
                }),
        };
        // Snow comes in flurries.
        let snows = near.keeps(|c| c == Condition::Snow);
        self.falls = snows * (0.6 + 0.4 * flurry);
        self.pipeline = Pipeline::nearest(&self.pipelines, wanted).unwrap_or_else(|| {
            if self.unmade == 0 {
                tracing::warn!(?wanted, "no porthole pipeline for the frame");
            }
            self.unmade += 1;
            0
        });
        // On the horizon: the island at landfall, with a ship hull down
        // off it, or icebergs in the high latitudes; drifting slowly by
        // as the ship sails on. The aurora on a high-latitude night.
        let mut scenery = Vec::new();
        let mut aurora = 0.0;
        let by = -(into - 0.5 * HOLD as f32) * SLIDES + near.slid();
        match condition {
            Condition::Landfall
                if self.coast.is_none() && self.settings.showings.land() != scene::Land::Open =>
            {
                scenery.push([
                    dice.range(-0.2, 0.25) + by,
                    dice.range(0.28, 0.45),
                    dice.range(0.026, 0.045),
                    0.0,
                ]);
                if dice.next() < 0.6 {
                    scenery.push([dice.range(-0.6, -0.3) + by, 0.12, 0.012, 0.0]);
                }
                scenery.push([
                    dice.range(-0.3, 0.4) - into * 2.0 * SLIDES + near.slid(),
                    0.022,
                    0.0045,
                    2.0,
                ]);
            }
            Condition::HighLatitude | Condition::Snow => {
                for _ in 0..2 + (dice.next() * 2.5) as usize {
                    scenery.push([
                        dice.range(-0.55, 0.55) + by,
                        dice.range(0.03, 0.11),
                        dice.range(0.01, 0.03),
                        // An iceberg, tabular to peaked.
                        1.0 + dice.next(),
                    ]);
                }
                // (Not before the sun is well down.)
                aurora = smooth(-0.05, -0.18, sun_elevation)
                    * (1.0 - light.day)
                    * dice.range(0.6, 1.0)
                    * near.keeps(|c| c == Condition::HighLatitude);
            }
            _ => {}
        }
        // In fog a lighthouse somewhere off the beam, its light turning
        // every twelve seconds, brighter the darker it is.
        let beacon = if condition == Condition::Fog {
            let turn = (sea / 12.0).rem_euclid(1.0) as f32 * std::f32::consts::TAU;
            let bright = (1.0 - 0.8 * light.day) * near.keeps(|c| c == Condition::Fog);
            [dice.range(-0.45, 0.45), turn.sin(), bright, turn.cos()]
        } else {
            [0.0; 4]
        };
        // By night there is none on a sea without a moon.
        let by_day = sun_elevation > -0.03;
        let glint = scale3(
            now.glint,
            steady * near.keeps(|c| c.glitters() && (by_day || c != Condition::StarryNight)),
        );
        // Where the moon is on the glass, and its face's right, up and
        // middle along the sun, for its phase: drawn there, flat, with no
        // ray to work out a pixel.
        let view = [tilt.cos(), tilt.sin(), pitch.cos(), pitch.sin()];
        let (moon_on_glass, moon_phase) = match glass_point(moon, view) {
            Some(at) => {
                // Larger than life, as it looks low over the sea.
                let radius = 0.022;
                let step = 1e-3;
                let here = ray(at, view);
                let along = |dx: f32, dy: f32| {
                    let there = ray([at[0] + dx, at[1] + dy], view);
                    let d = [there[0] - here[0], there[1] - here[1], there[2] - here[2]];
                    let length = dot3(d, d).sqrt();
                    (scale3(d, 1.0 / length), length / step)
                };
                let (right, scale) = along(step, 0.0);
                let (up, _) = along(0.0, step);
                (
                    [at[0], at[1], scale / radius, 0.0],
                    [dot3(right, sun), dot3(up, sun), dot3(moon, sun), 0.0],
                )
            }
            // Behind: far off the glass.
            None => ([1e3, 1e3, 1.0, 0.0], [0.0; 4]),
        };
        // Foam is whiter than the sky it lies under.
        let foam = mix3(scale3(light.horizon, 1.7), light.cloud_lit, 0.3);
        // (A hurricane's stand as a sheet of hills instead, which rises from
        // a flat sea.)
        let flat = near.keeps(|c| !c.towering());
        let heaves = seas.map(|sea| sea[3] * flat);
        let up = ride.as_ref().map_or([flat, 0.0], |r| r.up);
        let heave = heaves[0].max(heaves[1]);
        // Smoothed over as the mist comes, which hides what is small.
        let steep = |sea: [f32; 4]| {
            [
                sea[0] * (1.0 - 0.75 * weathered),
                sea[1] * (1.0 - 0.9 * weathered),
            ]
        };
        let [steep, next_steep] = seas.map(steep);
        let mut hidden = [[0; 4]; 21];
        let great_seas = ride.as_ref().map_or([[0.0; 4]; 6], |r| {
            let [a, b, c, d, e] = r.seas;
            let (hides, [left, middle, right]) = r.hidden();
            hidden = hides;
            [a, b, c, d, e, [r.eye, left, middle, right]]
        });
        let eye = Eye {
            view,
            haze,
            pixel: 1.0 / FIELD,
        };
        // The bolts on the level glass, down to the sea's far crests.
        let sea_line = eye.toward(0.0, 0.5 * heave).map_or(0.0, |p| p[1]);
        let mut bolts = [[0.0f32; 4]; 2 * BOLTS];
        for (to, bolt) in bolts.chunks_mut(2).zip(&gale.bolts) {
            let foot = [bolt.foot[0], bolt.foot[1].max(0.5 * heave)];
            let ends = (
                eye.toward(bolt.top[0], bolt.top[1]),
                eye.toward(foot[0], foot[1]),
            );
            if let (Some(a), Some(b)) = ends {
                to[0] = [a[0], a[1], b[0], b[1]];
                to[1] = [bolt.seed, bolt.bright, bolt.branches, sea_line];
            }
        }
        let stars = light.stars * lights * stars_through_mist;
        let look = Look {
            clock: sea,
            lamps: if sun_shown { 0.0 } else { 1.0 - light.day },
            sun,
            scenery: &scenery,
            wave: wave.0,
            slid: near.slid(),
            settled: near.settled(),
        };
        let (shapes, surge, soft) = {
            let _sights = tracing::trace_span!("porthole sights").entered();
            self.sights(stop, into, f, &eye, &look)
        };
        let aurora = aurora * (1.0 + 1.5 * surge);
        let band = sights::band(&shapes, &self.drawn);
        let [first, rows] = sights::rows(band);
        Params {
            frame: [SIZE as f32 * 0.5, SIZE as f32 * 0.5, FIELD, 1.0 / FIELD],
            view,
            // The lens; and how fast the haze over the horizon thins
            // upwards; and how fast waves fade with the square of their
            // distance, as a pixel's footprint on the sea outgrows them.
            optics: [LENS, EYE, 1.0 / (haze * 250.0), 30.0 * LENS / (FIELD * EYE)],
            sun: [
                sun[0],
                sun[1],
                sun[2],
                sights::sun_radius(looms, sun_elevation),
            ],
            sun_light: [
                light.disc[0] * lights,
                light.disc[1] * lights,
                light.disc[2] * lights,
                1.6,
            ],
            // Larger than life, as it looks low over the sea.
            moon: moon_on_glass,
            moon_phase: [
                moon_phase[0],
                moon_phase[1],
                moon_phase[2],
                stars * near.keeps(|c| c == Condition::StarryNight),
            ],
            moon_light: [
                light.moon[0] * lights,
                light.moon[1] * lights,
                light.moon[2] * lights,
                0.03,
            ],
            zenith: [light.zenith[0], light.zenith[1], light.zenith[2], stars],
            horizon: [light.horizon[0], light.horizon[1], light.horizon[2], haze],
            glow: [
                light.glow[0],
                light.glow[1],
                light.glow[2],
                // How high the great seas stand, or how the sea glows.
                if condition.towering() {
                    near.keeps(Condition::towering)
                } else {
                    near.keeps(Condition::glows)
                },
            ],
            water: [
                water[0], water[1], water[2],
                // How far over the horizon the far seas heave, a sine.
                heave,
            ],
            cloud_shade: [
                light.cloud_shade[0],
                light.cloud_shade[1],
                light.cloud_shade[2],
                // The wash along the hull, which a hurricane has not.
                near.keeps(|c| !c.towering()),
            ],
            cloud_lit: [
                light.cloud_lit[0],
                light.cloud_lit[1],
                light.cloud_lit[2],
                now.veil,
            ],
            light: [lamp[0], lamp[1], lamp[2], lamp_strength],
            strip: [drift, 1.0 / STRIP, 1.0 / STRIP_TOP, 0.0],
            // (The bake has its own: `bake_clouds`.)
            bake: [0.0, snows, 0.0, sunny],
            bake_seed: [0.0; 4],
            cloud_sun: [0.0; 4],
            waves: [steep[0], steep[1], 1.0 / (long * 3.0), 1.0 / (short * 3.0)],
            wave_shift: [bx, bz, cx, cz],
            glint: [glint[0], glint[1], glint[2], now.smooth.exp()],
            foam: [foam[0], foam[1], foam[2], seas[0][2]],
            rain: [
                rain,
                (sea % 1000.0) as f32,
                (slant * 0.4).cos(),
                (slant * 0.4).sin(),
            ],
            drops,
            green: [
                wave.0,
                wave.1,
                (sea % 1000.0) as f32,
                near.keeps(|c| c == Condition::Gale) * (1.0 - smooth(0.2, 0.5, weathered)),
            ],
            flash: [
                // None on the sea of one that never comes down to it.
                if gale.bolts[0].foot[1] > 0.0 {
                    0.0
                } else {
                    gale.bolts[0].bright
                },
                gale.flash,
                gale.bolts[0].foot[0],
                gale.bolts[0].top[1],
            ],
            bolts,
            beacon,
            shapes,
            scene_look: [
                0.0,
                aurora,
                // Ships' lamps, lit once the sun is out of sight.
                look.lamps,
                (sea % 9000.0) as f32,
            ],
            mist: [
                mist_colour[0],
                mist_colour[1],
                mist_colour[2],
                if covered >= 1.0 { 1.0 } else { weathered },
            ],
            mist_edge: [
                0.0,
                band[0],
                band[1],
                // Nothing is drawn behind it while it hides it all.
                if covered >= 1.0 { 1.03 } else { 0.0 },
            ],
            wave: [
                wave.2,
                if matches!(cover, Cover::Wave(_)) {
                    1.0
                } else {
                    0.0
                },
                drains,
                struck,
            ],
            swell: great_seas,
            hidden,
            // (From ahead, to the right, as the sea does.)
            turn: [front[0], front[1], -1.0, now.banks],
            strips,
            next_sea: [next_steep[0], next_steep[1], seas[1][2], come],
            heaves: [heaves[0], heaves[1], up[0], up[1]],
            sets: [sx, sz, 1.0 / (long * 3.0 * SETS), CLINGS * slant],
            layer: [first as f32, rows as f32, 0.0, 0.0],
            dusk: light.dusk,
            soft,
        }
    }

    /// The shapes of the stop's sights and of the scenery on its horizon,
    /// `into` the stop at `f` through the day, as `eye` sees them, and how
    /// much the aurora surges; and the log of the sights as they are first
    /// seen.
    fn sights(
        &mut self,
        stop: i64,
        into: f32,
        f: f32,
        eye: &Eye,
        look: &Look,
    ) -> ([Shape; sights::SHAPES], f32, [f32; 4]) {
        let scenery =
            look.scenery.iter().enumerate().filter_map(|(i, &thing)| {
                sights::landmark(thing, i, eye).map(|s| (Kind::Scenery, s))
            });
        let coast = self.coast.and_then(|coast| {
            let seed = self.seed.unwrap_or(0);
            let snow = self.condition == Condition::HighLatitude;
            sights::coast(coast, seed, stop, into, snow, eye, look).map(|s| (Kind::Coast, s))
        });
        let mut shapes: Vec<(Kind, Shape)> = coast.into_iter().chain(scenery).collect();
        let mut surge = 0.0;
        for planned in &self.planned {
            let age = into - planned.start;
            let before = shapes.len();
            if !(self.passage.rushing() && planned.sight.flashes()) {
                planned.shapes(age, eye, look, &mut shapes);
            }
            let surging = planned.surge(age);
            surge += surging;
            // Into the log when first seen.
            let seen = shapes.len() > before || surging > 0.3;
            if seen && !self.passage.back() && !self.logged.contains(&(stop, planned.sight)) {
                self.logged.push((stop, planned.sight));
                if self.logged.len() > 16 {
                    self.logged.remove(0);
                }
                self.log.push((self.hours.words(f), planned.words()));
                if self.log.len() > 3 {
                    self.log.remove(0);
                }
                Self::write_log(
                    &mut self.barometer.log,
                    self.hours.words(f),
                    planned.words(),
                );
            }
        }
        // (Drops on the glass show the layer, so then all is in it.)
        let dry = self.condition.weather().rain == 0.0 && self.glass.drops.is_empty();
        let horizon = dry.then(|| eye.horizon()).flatten();
        let (shapes, drawn, soft) = sights::sorted(shapes, horizon);
        self.drawn = drawn;
        (shapes, surge, soft)
    }

    /// The coast on the horizon of stop `stop`, if it is in sight of one.
    fn coast_of(seed: u64, stop: i64) -> Option<Coast> {
        Self::sights_of(seed, stop, Hours::default(), &Showings::default()).1
    }

    /// The sights of stop `stop` and the coast on its horizon, when the stops
    /// have the hours `hours` and things show as often as `showings` has it.
    fn sights_of(
        seed: u64,
        stop: i64,
        hours: Hours,
        showings: &Showings,
    ) -> (Vec<Planned>, Option<Coast>) {
        let condition = Self::condition_in(seed, stop, hours);
        // For the hour its weather was chosen for.
        let middle = middle_of(hours.of(stop));
        let (part, sun) = (part_of_day(middle), sun_at(middle).1);
        let planned = sights::plan(seed, stop, condition, part, sun, showings);
        let coast = sights::coast_of(seed, stop, condition, &planned, showings);
        (planned, coast)
    }

    /// Plan the sights of `stop`, `f` through the day, if they are not yet.
    fn plan(&mut self, seed: u64, stop: i64, f: f32) {
        let of = (seed, stop, self.settings.hours_by());
        let comes = self.planned_for != Some(of);
        let replan = std::mem::take(&mut self.replan);
        if !comes && !replan {
            return;
        }
        // A new visit starts a new log.
        if self.planned_for.is_none_or(|(was, ..)| was != seed) {
            self.log.clear();
            self.logged.clear();
            self.barometer.log.clear();
        }
        if comes {
            self.chart(seed, stop, f);
        }
        self.planned_for = Some(of);
        (self.planned, self.coast) = match self.forced {
            // Shown alone.
            Some(sight) => {
                let whole = HOLD as f32 - MIST_OUT - MIST_IN - 2.0;
                let length = whole.min(sight.lasts());
                let planned = Planned {
                    sight,
                    start: MIST_OUT + 1.0 + 0.5 * (whole - length),
                    length,
                    seed: seed ^ stop as u64,
                };
                (vec![planned], None)
            }
            None => Self::sights_of(seed, stop, self.hours, &self.settings.showings),
        };
        if let Some(coast) = self.coast
            && comes
        {
            let time = self.hours.words(f);
            Self::write_log(&mut self.barometer.log, time, coast.words().into());
        }
    }

    /// At the start of `stop` (at `f` through the day): into the logbook
    /// with its weather and position, and when each weather comes next.
    fn chart(&mut self, seed: u64, stop: i64, f: f32) {
        let weather = self.condition.weather();
        let entry = format!("{} · {}", weather.name, self.position());
        Self::write_log(&mut self.barometer.log, self.hours.words(f), entry);
        let coming: Vec<Condition> = (1..=AHEAD)
            .map(|k| Self::condition_in(seed, stop + k, self.hours))
            .collect();
        self.ahead = WEATHERS
            .iter()
            .map(|w| {
                if w.condition == self.condition {
                    return Some(0);
                }
                let k = coming.iter().position(|&c| c == w.condition)? as i64 + 1;
                Some(k)
            })
            .collect();
        self.barometer.here = WEATHERS
            .iter()
            .position(|w| w.condition == self.condition)
            .unwrap_or(0);
        self.barometer.weathers = WEATHERS
            .iter()
            .zip(&self.ahead)
            .map(|(w, ahead)| {
                let when = match *ahead {
                    Some(0) => "Here now".to_string(),
                    Some(k) if self.hours.stands() => {
                        let minutes = (k as f64 * HOLD / 60.0).ceil() as i64;
                        format!("In about {minutes} min")
                    }
                    Some(k) => {
                        let hours = (k as f64 * HOLD / DAY * 24.0).round() as i64;
                        let at = ((stop + k) as f64 * HOLD / DAY).rem_euclid(1.0) as f32;
                        format!("In about {hours} h · at {}", ship_time(at))
                    }
                    None if self.settings.weather.is_some() => "Not in this scene".to_string(),
                    None => "Not in the days ahead".to_string(),
                };
                WeatherRow {
                    name: w.name.to_string(),
                    when,
                    ahead: *ahead,
                }
            })
            .collect();
    }

    /// An entry at `time` into `log`, which keeps the last [`LOGBOOK`].
    fn write_log(log: &mut Vec<(String, String)>, time: String, entry: String) {
        log.push((time, entry));
        if log.len() > LOGBOOK {
            log.remove(0);
        }
    }

    /// The mist's colour under `light`: the glass lit from outside, the
    /// sky's brightness spread through it.
    fn mist_colour(light: &Light) -> [f32; 3] {
        scale3(mix3(light.horizon, light.cloud_lit, 0.4), 1.05)
    }

    #[cfg(test)]
    fn frame_at(&mut self, gpu: &Graphics, seconds: f64, seed: u64) -> Vec<u8> {
        let mut params = self.params(seconds, seed);
        self.draw(gpu, &mut params, 0).expect("a frame");
        self.lens.read_back(gpu, 0)
    }

    /// Seconds after the start of the visit with `seed` at which the
    /// voyage's clock reads `clock`.
    #[cfg(test)]
    fn seconds_for(&mut self, clock: f64, seed: u64) -> f64 {
        self.params(0.0, seed);
        clock - self.shift
    }

    /// A frame of the condition named `name` 40 s into its first stop, for
    /// the picker's thumbnails.
    #[cfg(test)]
    pub(crate) fn render_condition(name: &str, seed: u64) -> Vec<u8> {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let mut scene = Porthole::new(&gpu).expect("a porthole");
        // By day where it comes by day.
        let stops = || {
            (0..(DAY / HOLD) as i64 * 40)
                .filter(|&k| Self::condition_of(seed, k).weather().name == name)
        };
        let by_day = stops().find(|&k| part_of_day(middle_of(k)) != NIGHT);
        let stop = by_day
            .or_else(|| stops().next())
            .expect("a stop with the condition");
        let seconds = scene.seconds_for(stop as f64 * HOLD + 40.0, seed);
        scene.frame_at(&gpu, seconds, seed)
    }

    /// The voyage's clock at a moment that shows `preview`'s sight, which is
    /// forced from here on; the visit's clock is the voyage's after this.
    fn sight_at(&mut self, seed: u64, preview: &sights::Preview) -> Option<f64> {
        self.params(0.0, seed);
        self.shift = 0.0;
        self.forced = Some(preview.sight);
        let stops = (0..(DAY / HOLD) as i64 * 16).filter(|&k| {
            Self::condition_of(seed, k) == preview.condition
                && part_of_day(middle_of(k)) & preview.when != 0
        });
        stops.take(8).find_map(|stop| {
            self.planned_for = None;
            let start = stop as f64 * HOLD + preview.from;
            let Some(kind) = preview.kind else {
                return Some(start);
            };
            let mut drawn = |from: f64| {
                (0..900).map(|i| from + i as f64 * 0.1).find(|&at| {
                    self.params(at, seed);
                    self.drawn.iter().any(|(k, _)| *k == kind as usize)
                })
            };
            // Then, `after` on, the next moment it is drawn again.
            drawn(start).and_then(|first| drawn(first + preview.after))
        })
    }

    /// The benchmark's steps on the visit with `seed`:
    ///
    /// - every weather, a quarter of a minute into its first stop;
    /// - every other pipeline the voyage draws with (a weather by night, under
    ///   the moon or an aurora, the glass wet, the gale's lightning and green
    ///   water, the mist of an arrival), at the first moment it does: what a
    ///   weather costs
    ///   goes by its pipeline, and one can cost half as much again as another;
    /// - every sight, forced, as it shows;
    /// - a change of weather to each kind of cloud: on its way, at the change
    ///   itself, where all of the heavens are drawn in a frame, and after it;
    /// - the barometer open over an aurora.
    fn benchmark(&mut self, seed: u64) -> Vec<Moment> {
        // (Two years of it.)
        let days = (DAY / HOLD) as i64 * 8;
        let mut conditions: Vec<Condition> =
            (0..days).map(|k| Self::condition_of(seed, k)).collect();
        let moment = |label: String, at: f64| Moment {
            label,
            at,
            sight: None,
            panel: false,
            fresh: false,
        };
        let mut out = Vec::new();
        self.forced = None;
        self.planned_for = None;
        self.params(0.0, seed);
        self.shift = 0.0;
        self.pending = 0;
        self.passage = Passage::none();
        self.skipped = 0.0;
        let mut seen = vec![false; self.pipelines.len()];
        for w in &WEATHERS {
            if let Some(stop) = conditions.iter().position(|&c| c == w.condition) {
                let at = stop as f64 * HOLD + 15.0;
                self.params(at, seed);
                seen[self.pipeline] = true;
                out.push(moment(w.name.to_string(), at));
            }
        }
        // Along the voyage until all have come up, through the stops whose
        // weather has some left: a few come rarely (the doldrums with the
        // sun and the moon both in view), so for many days if need be.
        let mut aurora = None;
        let quarters = HOLD as usize * 4;
        for k in 0..days as usize * 48 * quarters {
            if k % quarters == 0 && seen.iter().all(|&s| s) {
                break;
            }
            let at = k as f64 * 0.25;
            let condition = match conditions.get(k / quarters) {
                Some(&condition) => condition,
                None if k % quarters == 0 => {
                    let condition = Self::condition_of(seed, (k / quarters) as i64);
                    conditions.push(condition);
                    condition
                }
                None => continue,
            };
            let left = |(p, &seen): (&Pipeline, &bool)| p.condition == condition && !seen;
            if !self.pipelines.iter().zip(&seen).any(left) {
                continue;
            }
            // As it is when the ship arrives there at once, and out of the stop
            // before.
            let into = (k % quarters) as f32 * 0.25;
            for fresh in [true, false] {
                if fresh && into >= MIST_OUT {
                    continue;
                }
                self.arrived = fresh.then_some((k / quarters) as i64);
                self.params(at, seed);
                if std::mem::replace(&mut seen[self.pipeline], true) {
                    continue;
                }
                let p = self.pipelines[self.pipeline];
                if p.aurora && !p.mist {
                    aurora = Some(at);
                }
                let part = part_name(part_of_day(middle_of(self.stop)));
                let name = p.condition.weather().name;
                out.push(Moment {
                    fresh,
                    ..moment(format!("{name} · {part}{}", p.shows()), at)
                });
            }
        }
        for preview in &sights::PREVIEWS {
            if let Some(at) = self.sight_at(seed, preview) {
                let name = preview.condition.weather().name;
                let what = preview.name.replace('-', " ");
                out.push(Moment {
                    sight: Some(preview.sight),
                    ..moment(format!("{name} · {what}"), at)
                });
            }
        }
        self.forced = None;
        for coast in Coast::ALL {
            let stop = (1..2_000).find(|&k| Self::coast_of(seed, k) == Some(coast));
            if let Some(stop) = stop {
                let name = Self::condition_of(seed, stop).weather().name;
                let label = format!("{name} · {}", coast.words());
                out.push(moment(label, (stop as f64 + 0.5) * HOLD));
            }
        }
        // Each kind of cloud is baked once.
        for clouds in Clouds::ALL {
            let into = (1..days as usize)
                .find(|&k| Self::clouds_of(seed, k as i64, Hours::default()) == clouds);
            if let Some(k) = into.map(|k| k - 1) {
                let (before, after) = (conditions[k].weather(), conditions[k + 1].weather());
                let label = format!("{} · changing to {}, {clouds:?}", before.name, after.name);
                let change = (k + 1) as f64 * HOLD;
                out.push(moment(format!("{label} · coming"), change - 4.0));
                out.push(moment(label.clone(), change - 0.1));
                out.push(moment(format!("{label} · going"), change + 4.0));
            }
        }
        if let Some(at) = aurora {
            let name = Condition::HighLatitude.weather().name;
            out.push(Moment {
                panel: true,
                ..moment(format!("{name} · night · barometer open"), at)
            });
        }
        out
    }

    /// Draw by `settings` from here on.
    fn go_by(&mut self, settings: Settings) {
        if self.settings.hours_by() != settings.hours_by() {
            self.hours = settings.hours();
        }
        if self.settings.take != settings.take {
            // Its first stop, from out of the mist.
            self.pending = 1;
        }
        self.replan |= self.settings.showings != settings.showings;
        self.settings = settings;
    }

    /// The clock as the HUD reads it: while time runs fast every ten minutes
    /// or so of the ship's, not every frame.
    fn read_clock(&self) -> f64 {
        const EVERY: f64 = 12.5;
        if self.passage.rushing() {
            (self.clock / EVERY).floor() * EVERY
        } else {
            self.clock
        }
    }

    /// The voyage's position: where it set out, moved along its course.
    fn position(&self) -> String {
        // A minute of latitude a nautical mile; the voyage's
        // clock runs 48 times the day's, so the ship covers ground at that.
        let hours = self.read_clock() / DAY * 24.0;
        let miles = KNOTS * hours as f32;
        let (s, c) = self.course.to_radians().sin_cos();
        let lat = (self.origin[0] + c * miles / 60.0).clamp(-70.0, 70.0);
        let lon = (self.origin[1] + s * miles / 60.0 / lat.to_radians().cos() + 180.0)
            .rem_euclid(360.0)
            - 180.0;
        let degrees = |v: f32, pos: char, neg: char| {
            let a = v.abs();
            format!(
                "{}°{:02}′{}",
                a as u32,
                ((a.fract()) * 60.0) as u32,
                if v >= 0.0 { pos } else { neg }
            )
        };
        format!("{} {}", degrees(lat, 'N', 'S'), degrees(lon, 'E', 'W'))
    }
}

impl Visual for Porthole {
    fn render(&mut self, gpu: &Graphics, seconds: f64, seed: u64, frame: usize) -> Result<()> {
        let mut phase = Phase::new(tracing::trace_span!("porthole params"));
        let mut params = self.params(seconds, seed);
        phase.next(tracing::trace_span!("porthole draw"));
        self.draw(gpu, &mut params, frame)
    }

    fn texture(&self, frame: usize) -> wgpu::Texture {
        self.lens.texture(frame)
    }

    fn travel(&mut self, legs: i32) {
        self.passage.travel(legs, self.clock);
    }

    fn whereabouts(&self) -> Option<String> {
        Some(self.condition.weather().name.to_string())
    }

    fn configure(&mut self, settings: &Settings) {
        self.go_by(settings.clone());
    }

    fn barometer(&self) -> Option<&Barometer> {
        (!self.barometer.weathers.is_empty()).then_some(&self.barometer)
    }

    /// From the barometer: on to the next stop with the weather of row
    /// `code`.
    fn order(&mut self, page: i32, code: i32) {
        if page != 0 {
            return;
        }
        if let Some(&Some(legs)) = self.ahead.get(code as usize)
            && legs > 0
        {
            tracing::info!(
                weather = WEATHERS[code as usize].name,
                legs,
                "sailing into the weather"
            );
            self.pending = legs as i32;
        }
    }

    /// Everything the voyage shows (`Porthole::benchmark`).
    fn diagnose(&mut self, step: usize) -> Option<(String, Option<f64>)> {
        let seed = self.seed?;
        self.go_by(Settings::default());
        if self.steps.as_ref().is_none_or(|(s, _)| *s != seed) {
            self.steps = Some((seed, self.benchmark(seed)));
        }
        let moment = self.steps.as_ref()?.1.get(step)?;
        let clock = 10_000.0 + step as f64 * 1_000.0;
        self.shift = moment.at - clock;
        self.pending = 0;
        self.passage = Passage::none();
        self.skipped = 0.0;
        self.forced = moment.sight;
        self.arrived = moment.fresh.then_some((moment.at / HOLD).floor() as i64);
        self.planned_for = None;
        self.panel = moment.panel;
        Some((moment.label.clone(), Some(clock)))
    }

    fn panel(&self) -> bool {
        self.panel
    }

    fn end_diagnosis(&mut self) {
        self.forced = None;
        self.panel = false;
        // The next frame starts a visit.
        self.planned_for = None;
        self.seed = None;
    }

    fn hud(&self) -> Option<Hud> {
        let weather = self.condition.weather();
        let f = self.hours.through(self.read_clock());
        let details = self.settings.details;
        if details == Detail::Off {
            return Some(Hud::default());
        }
        let mut lines = vec![
            (weather.name.to_string(), weather.what.to_string()),
            (
                "Ship's time".into(),
                format!(
                    "{} · {}",
                    self.hours.words(f),
                    self.hours.season(self.seed.unwrap_or(0), self.stop).name()
                ),
            ),
            ("Position".into(), self.position()),
            (
                "Course".into(),
                format!("{:03}° · {KNOTS:.0} kn", self.course as u32),
            ),
            (
                "Wind".into(),
                format!("Force {} · {}", weather.force, weather.wind),
            ),
            ("Sea".into(), weather.sea.into()),
            ("Barometer".into(), format!("{:.0} hPa", weather.pressure)),
        ];
        if details == Detail::Short {
            lines.truncate(2);
        }
        let lines = lines.into_iter().chain(self.log.iter().cloned()).collect();
        Some(Hud {
            title: "AT SEA".into(),
            lines,
            ..Hud::default()
        })
    }
}

/// A frame `seconds` into the visit with `seed`, its HUD, and its barometer
/// and logbook, filled as the voyage to it would have filled them: for the
/// UI's previews.
#[cfg(test)]
pub(crate) fn render_once(seed: u64, seconds: f64) -> (Vec<u8>, Hud, Barometer) {
    let gpu = crate::gpu::headless().expect("a GPU adapter");
    let mut scene = Porthole::new(&gpu).expect("a porthole");
    let mut t = 0.0;
    while t < seconds {
        scene.params(t, seed);
        t += 0.5;
    }
    let pixels = scene.frame_at(&gpu, seconds, seed);
    let hud = scene.hud().expect("a HUD");
    (pixels, hud, scene.barometer.clone())
}

#[cfg(test)]
mod tests {
    use super::settings::Time;
    use super::*;

    /// At an hour that stands the weather suits it, still changes at every
    /// stop, and comes round to all that do.
    #[test]
    fn a_standing_hour_keeps_its_weather_changing() {
        for time in [Time::Dawn, Time::Noon, Time::Evening, Time::Night] {
            let hours = Hours::new(time);
            let part = part_of_day(middle_of(hours.of(0)));
            let at = |stop: i64| Porthole::condition_in(5, stop, hours);
            let mut seen = Vec::new();
            for stop in 0..(DAY / HOLD) as i64 * 4 {
                assert!(at(stop).weather().when & part != 0);
                let season = hours.season(5, stop);
                assert!(at(stop).comes(season, part), "{time:?} {stop}");
                assert_ne!(at(stop), at(stop + 1), "{time:?} {stop}");
                if !seen.contains(&at(stop)) {
                    seen.push(at(stop));
                }
            }
            // (Of sixty stops' seasons: all there are.)
            let seasons = SEASONS.iter().fold(0, |all, s| all | s.bit());
            let suits = WEATHERS
                .iter()
                .filter(|w| w.when & part != 0 && w.condition.seasons() & seasons != 0);
            assert_eq!(seen.len(), suits.count(), "{time:?}");
        }
    }

    #[test]
    fn every_part_of_the_day_has_weather() {
        for part in [DAWN, MORNING, MIDDAY, AFTERNOON, DUSK, NIGHT] {
            for season in SEASONS {
                let suits = WEATHERS.iter().filter(|w| w.condition.comes(season, part));
                let suits = suits.count();
                assert!(suits >= 2, "{season:?}, part {part}: {suits} conditions");
            }
        }
        for (i, w) in WEATHERS.iter().enumerate() {
            assert_eq!(w.condition.index(), i);
        }
    }

    /// The barometer names every weather, the one the ship is in among
    /// them, and an order on it brings the next stop with that weather; the
    /// logbook has the stop in it.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn the_barometer_sails_into_its_weather() {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let mut scene = Porthole::new(&gpu).expect("a porthole");
        let seed = 9;
        scene.params(10.0, seed);
        let barometer = scene.barometer().expect("a barometer").clone();
        assert_eq!(barometer.weathers.len(), WEATHERS.len());
        assert_eq!(barometer.weathers[barometer.here].ahead, Some(0));
        assert!(
            barometer
                .log
                .last()
                .unwrap()
                .1
                .starts_with(scene.condition.weather().name)
        );
        let (row, legs) = barometer
            .weathers
            .iter()
            .enumerate()
            .find_map(|(i, w)| w.ahead.filter(|&k| k > 1).map(|k| (i, k)))
            .expect("a weather a few stops ahead");
        let from = scene.stop;
        scene.order(0, row as i32);
        scene.params(11.0, seed);
        assert_eq!(scene.stop, from + legs);
        assert_eq!(scene.condition, WEATHERS[row].condition);
        assert_eq!(scene.barometer.here, row);
    }

    /// At an arrival the sky, drawn a slice a frame, is done before the glass is
    /// seen through, and is the sky drawn at once; and the next stop's clouds,
    /// baked while frames are shown, are those baked at once.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn the_sky_changes_unseen() {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let seed = 11;
        for condition in [Condition::Thunderhead, Condition::Hurricane] {
            let stop = (1..2000)
                .find(|&k| Porthole::condition_of(seed, k) == condition)
                .expect("a stop with it");
            let begins = stop as f64 * HOLD;
            let mut sliced = Porthole::new(&gpu).expect("a porthole");
            let start = sliced.seconds_for(begins, seed);
            sliced.frame_at(&gpu, start - 30.0, seed);
            sliced.strips = [None; 2];
            let of = (seed, stop, sliced.settings.hours_by());
            let mut frames = 0;
            for k in 0..60 {
                sliced.arrived = Some(stop);
                sliced.frame_at(&gpu, start + 0.001 + k as f64 / 60.0, seed);
                let sky = sliced.sky.as_ref().expect("a sky");
                if sliced.baked(of) == BAKE[0] && sky.heavens >= SLICES {
                    frames = k + 1;
                    break;
                }
            }
            assert_eq!(
                frames,
                BAKE[0].div_ceil(QUICKLY),
                "frames for {condition:?}"
            );
            assert!(frames as f32 / 60.0 < HIDDEN);
            // And the next stop's, as the kiosk bakes them.
            for k in 0..BAKE[0] / SLOWLY + SLICES {
                // (Long enough before the frames below for their glass to be
                // made afresh, as the other's is: `Glass::follow`.)
                sliced.frame_at(&gpu, start + 12.0 + f64::from(k) / 60.0, seed);
            }
            let next = (seed, stop + 1, sliced.settings.hours_by());
            assert_eq!(sliced.baked(next), BAKE[0]);
            let mut whole = Porthole::new(&gpu).expect("a porthole");
            whole.seconds_for(begins, seed);
            // It has rained as long on both their glasses.
            whole.arrived = Some(stop);
            whole.frame_at(&gpu, start + 15.0, seed);
            for into in [30.0, HOLD - 3.0] {
                let a = sliced.frame_at(&gpu, start + into, seed);
                let b = whole.frame_at(&gpu, start + into, seed);
                let off = a.iter().zip(&b).filter(|(a, b)| a != b).count();
                assert_eq!(off, 0, "{condition:?} {into} s in");
            }
        }
    }

    /// One strip of clouds holds the view all through any stop and the change
    /// of weather either side.
    #[test]
    fn a_strip_of_clouds_lasts_its_stop() {
        for stop in 0..200 {
            let of = (3, stop, Settings::default().hours_by());
            let (clouded, _) = Porthole::clouded(of, Hours::default());
            for into in [-TURN, HOLD as f32 + TURN] {
                let drifted = clouded.drifted(into);
                assert!(drifted.abs() <= DRIFT, "{drifted} {into} s into {stop}");
            }
        }
    }

    /// What only one weather has is gone at the change and all there once it is
    /// over; what both have stays; and the two halves of a change meet.
    #[test]
    fn a_change_of_weather_meets_in_the_middle() {
        let near = |was, now, next, into| Near {
            was,
            now,
            next,
            into,
            fresh: false,
        };
        let (calm, gale, storm) = (
            Condition::TradeWinds,
            Condition::Gale,
            Condition::Thunderstorm,
        );
        let end = HOLD as f32;
        let rains = |c: Condition| c.weather().rain > 0.0;
        assert_eq!(near(calm, gale, calm, 0.0).keeps(rains), 0.0);
        assert_eq!(near(calm, gale, calm, end).keeps(rains), 0.0);
        assert_eq!(near(calm, gale, calm, 50.0).keeps(rains), 1.0);
        assert_eq!(near(storm, gale, storm, 0.0).keeps(rains), 1.0);
        for (a, b) in [(calm, gale), (gale, storm), (gale, calm), (storm, gale)] {
            let before = near(calm, a, b, end - 1e-3);
            let after = near(a, b, calm, 1e-3);
            let (rain, slant) = before.rain();
            let (rain_on, slant_on) = after.rain();
            assert!((rain - rain_on).abs() < 0.01, "{a:?} {b:?}");
            assert!(rain == 0.0 || (slant - slant_on).abs() < 0.01);
            let (side, over) = before.turning().expect("a change");
            let (side_on, over_on) = after.turning().expect("a change");
            assert_eq!((side, side_on), (1, -1));
            assert!((over - over_on).abs() < 1e-3);
            // Off at the left, in at the right, out of sight between.
            assert!(before.slid() < -1.4 && after.slid() > 1.4);
        }
    }

    /// The great seas are flat before they come and after they have gone, and
    /// all there between; they come from afar and go from afar.
    #[test]
    fn great_seas_come_from_afar() {
        let mut ride = Ride::at(700.0, Often::Normal);
        let places = [(0.0, 0.2), (-20.0, 20.0), (20.0, 20.0), (0.0, 5000.0)];
        for coming in [true, false] {
            for (much, all) in [(0.0, 0.0), (1.0, 1.0)] {
                ride.up = [much, f32::from(u8::from(coming))];
                for (x, z) in places {
                    assert!((ride.stands(x, z) - all).abs() < 1e-5, "{much} {x} {z}");
                }
            }
        }
        ride.up = [0.5, 1.0];
        assert!(ride.stands(0.0, 500.0) > ride.stands(0.0, 5.0));
        assert!(ride.stands(15.0, 20.0) > ride.stands(-15.0, 20.0));
        ride.up = [0.5, 0.0];
        assert!(ride.stands(0.0, 500.0) < ride.stands(0.0, 5.0));
    }

    /// The next sky is nowhere as a change begins and everywhere as it ends, on
    /// the horizon ahead first.
    #[test]
    fn the_next_sky_comes_from_the_horizon() {
        for soft in [0.4, 1.6] {
            for bearing in [-0.6, 0.0, 0.6] {
                for up in [0.0, 0.3, 0.9 * STRIP_TOP] {
                    assert!(sky_come([0.0, soft], bearing, up) < 1e-6);
                    assert!(sky_come([1.0, soft], bearing, up) > 0.999);
                }
            }
            let half = |bearing, up| sky_come([0.4, soft], bearing, up);
            assert!(half(0.0, 0.0) > half(0.0, 0.5));
            assert!(half(0.6, 0.3) > half(-0.6, 0.3));
        }
    }

    /// The sun and the moon never leap at a change of stop, whatever hours the
    /// stops have, but for where the sky's lights are out.
    #[test]
    fn the_sky_goes_on_through_a_change() {
        for time in [Time::Auto, Time::Dawn, Time::Night] {
            for weather in [None, Some(Condition::Gale), Some(Condition::TradeWinds)] {
                let hours = Hours::new(time).under(weather);
                let mut last: Option<(f32, f32)> = None;
                for k in 0..(40.0 * HOLD * 10.0) as usize {
                    let clock = k as f64 / 10.0;
                    let near = Porthole::near(5, clock, hours, None);
                    let stop = (clock / HOLD).floor() as i64;
                    let (f, steady) = Porthole::hour(hours, stop, &near);
                    if let Some((before, _)) = last {
                        let off = (f - before + 0.5).rem_euclid(1.0) - 0.5;
                        // Half a day in 24 s at the most.
                        assert!(off.abs() < 0.005, "{time:?} {weather:?} {clock}: {off}");
                    }
                    last = Some((f, steady));
                }
            }
        }
    }

    /// Nothing leaps from the last frame of one stop to the first of the next:
    /// for a day's changes and more, the two pictures. Prints how far apart
    /// they are; with `LENS_PREVIEW_DIR`, each change as it goes, a picture every
    /// three seconds.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn a_change_has_no_seam() {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let dir = std::env::var_os("LENS_PREVIEW_DIR").map(std::path::PathBuf::from);
        let only = std::env::var("LENS_STEPS").unwrap_or_default();
        let seed = 11;
        let mut scene = Porthole::new(&gpu).expect("a porthole");
        let mut pairs: Vec<(Condition, Condition)> = Vec::new();
        let mut worst: Vec<(f64, String)> = Vec::new();
        for stop in 1..400 {
            let pair = (
                Porthole::condition_of(seed, stop - 1),
                Porthole::condition_of(seed, stop),
            );
            let name = format!("{:?}-{:?}", pair.0, pair.1);
            if pairs.contains(&pair) || !only.split('|').any(|w| name.contains(w)) {
                continue;
            }
            pairs.push(pair);
            let change = scene.seconds_for(stop as f64 * HOLD, seed);
            // All but what moves by itself: the frames are a thousandth of a
            // second apart.
            let before = scene.frame_at(&gpu, change - 0.0005, seed);
            let after = scene.frame_at(&gpu, change + 0.0005, seed);
            let apart: u64 = before
                .iter()
                .zip(&after)
                .map(|(a, b)| u64::from(a.abs_diff(*b)))
                .sum();
            let apart = apart as f64 / before.len() as f64;
            worst.push((apart, name.clone()));
            if let Some(dir) = dir.as_ref().filter(|_| apart > 0.5) {
                for (which, pixels) in [("a", &before), ("b", &after)] {
                    let kind = image::ExtendedColorType::Rgba8;
                    let path = dir.join(format!("seam-{name}-{which}.png"));
                    image::save_buffer(&path, pixels, SIZE, SIZE, kind).expect("a picture");
                }
            }
            if let Some(dir) = &dir {
                let mut shoot = |name: String, at: f64| {
                    let pixels = scene.frame_at(&gpu, at, seed);
                    let kind = image::ExtendedColorType::Rgba8;
                    let path = dir.join(name);
                    image::save_buffer(&path, &pixels, SIZE, SIZE, kind).expect("a picture");
                };
                for k in 0..9 {
                    let at = change + (k as f64 - 4.0) * 3.0 - 0.001;
                    shoot(format!("turn-{stop:03}-{name}-{k}.png"), at);
                }
            }
        }
        worst.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (apart, name) in &worst {
            println!("{apart:6.3} of 255: {name}");
        }
        assert_eq!(scene.unmade, 0);
        assert!(worst[0].0 < 1.0, "a seam: {:?}", worst[0]);
    }

    /// A few days' sunrises and sunsets from before to after, and one in the high
    /// latitudes, keep to [`BUDGET`]; and pictures of them, to look at
    /// (`LENS_PREVIEW_DIR`; `LENS_STEPS`, of the form `1/2`, takes every second
    /// of them, from the first).
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn the_sunrises_and_sunsets() {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let dir = std::env::var_os("LENS_PREVIEW_DIR").map(std::path::PathBuf::from);
        let part = std::env::var("LENS_STEPS").unwrap_or_default();
        let (nth, of) = part.split_once('/').unwrap_or(("1", "1"));
        let (nth, of): (usize, usize) = (nth.parse().unwrap_or(1), of.parse().unwrap_or(1));
        let seed = 11;
        let stops = (DAY / HOLD) as i64;
        let mut scene = Porthole::new(&gpu).expect("a porthole");
        let low = (1..7).flat_map(|day| [(day, 0, "rise"), (day, 13, "set")]);
        let north = (7..400)
            .find(|day| Porthole::condition_of(seed, day * stops + 13) == Condition::HighLatitude)
            .expect("a sunset in the high latitudes");
        let low = low.chain([(north, 13, "set")]);
        let mut took: Vec<(f64, String)> = Vec::new();
        for (day, stop, what) in low.skip(nth - 1).step_by(of) {
            let stop = day * stops + stop;
            let condition = Porthole::condition_of(seed, stop);
            let begins = scene.seconds_for(stop as f64 * HOLD, seed);
            for into in [14.0, 32.0, 42.0, 50.0, 58.0, 68.0, 84.0, 120.0] {
                let pixels = scene.frame_at(&gpu, begins + into, seed);
                let name = format!("{what}-{day}-{condition:?}-{into:03}.png");
                let mut some = Vec::new();
                for frame in 1..30 {
                    let begun = std::time::Instant::now();
                    let at = begins + into + f64::from(frame) / 60.0;
                    let mut params = scene.params(at, seed);
                    scene.draw(&gpu, &mut params, 0).expect("a frame");
                    gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
                    if frame >= 10 {
                        some.push(begun.elapsed().as_secs_f64() * 1e3);
                    }
                }
                some.sort_by(f64::total_cmp);
                took.push((some[some.len() / 2], name.clone()));
                if let Some(dir) = &dir {
                    let kind = image::ExtendedColorType::Rgba8;
                    image::save_buffer(dir.join(name), &pixels, SIZE, SIZE, kind)
                        .expect("a picture");
                }
            }
        }
        took.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (usual, name) in took.iter().take(15) {
            println!("  {usual:5.1} ms: {name}");
        }
        assert_eq!(scene.unmade, 0);
        assert!(took[0].0 <= BUDGET, "over the budget");
    }

    /// Everything the benchmark has, settled, keeps to [`BUDGET`]: prints the
    /// slowest and fails by any over it. `LENS_STEPS`, of the form `1/2`, takes
    /// every second step, from the first.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn everything_keeps_its_time() {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let part = std::env::var("LENS_STEPS").unwrap_or_default();
        let (nth, of) = part.split_once('/').unwrap_or(("1", "1"));
        let (nth, of): (usize, usize) = (nth.parse().unwrap_or(1), of.parse().unwrap_or(1));
        let mut took: Vec<(f64, f64, String)> = Vec::new();
        // Two voyages, for they differ in what comes together: one of them the
        // app's own benchmark's.
        for seed in [11, crate::diagnostics::SEED] {
            let mut scene = Porthole::new(&gpu).expect("a porthole");
            scene.params(0.0, seed);
            for step in (nth - 1..).step_by(of) {
                let Some((label, clock)) = scene.diagnose(step) else {
                    break;
                };
                let clock = clock.expect("a clock");
                let mut some = Vec::new();
                for frame in 0..30 {
                    let begun = std::time::Instant::now();
                    let at = clock + f64::from(frame) / 60.0;
                    let mut params = scene.params(at, seed);
                    scene.draw(&gpu, &mut params, 0).expect("a frame");
                    gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
                    // (The sky is drawn whole in the first.)
                    if frame >= 10 {
                        some.push(begun.elapsed().as_secs_f64() * 1e3);
                    }
                }
                some.sort_by(f64::total_cmp);
                took.push((
                    some[some.len() / 2],
                    some[some.len() - 2],
                    format!("{label} ({} of {seed:x})", step + 1),
                ));
            }
        }
        took.sort_by(|a, b| b.0.total_cmp(&a.0));
        let over = took.iter().filter(|t| t.0 > BUDGET).count();
        println!("{over} of {} over {BUDGET} ms", took.len());
        for (usual, most, label) in took.iter().take(over.max(25)) {
            println!("  {usual:5.1} mostly, {most:5.1} at most: {label}");
        }
        assert_eq!(over, 0, "over the budget");
    }

    /// Every frame of a few changes of weather, as the kiosk draws them: prints
    /// the slowest and what most take, and the longest in which the next clouds
    /// were baked.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn a_change_keeps_its_pace() {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let seed = 11;
        let mut done: Vec<Condition> = Vec::new();
        for stop in 1..400 {
            let coming = Porthole::condition_of(seed, stop);
            if done.contains(&coming) || done.len() == 3 {
                continue;
            }
            let stormy = coming.weather().rain > 0.0;
            if done
                .iter()
                .filter(|c| (c.weather().rain > 0.0) == stormy)
                .count()
                == 2
            {
                continue;
            }
            done.push(coming);
            let mut scene = Porthole::new(&gpu).expect("a porthole");
            let change = scene.seconds_for(stop as f64 * HOLD, seed);
            scene.frame_at(&gpu, change - 14.5, seed);
            let mut took = Vec::new();
            for frame in 0..31 * 60 {
                let begun = std::time::Instant::now();
                let at = frame as f64 / 60.0 - 14.5;
                let mut params = scene.params(change + at, seed);
                scene.draw(&gpu, &mut params, 0).expect("a frame");
                gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
                if frame > 30 {
                    took.push((begun.elapsed().as_secs_f64() * 1e3, at));
                }
            }
            let most = |from: f64, to: f64| {
                let some = took.iter().filter(|(_, at)| (from..to).contains(at));
                let mut some: Vec<_> = some.copied().collect();
                some.sort_by(|a, b| a.0.total_cmp(&b.0));
                let n = some.len();
                format!(
                    "{:5.1} mostly {:5.1} of 20 19 {:5.1} ms at {:5.1} s",
                    some[n / 2].0,
                    some[n * 19 / 20].0,
                    some[n - 1].0,
                    some[n - 1].1
                )
            };
            let going = Porthole::condition_of(seed, stop - 1);
            println!("{going:?} to {coming:?}");
            println!("  before  {}", most(-13.9, -12.0));
            println!("  turning {}", most(-12.0, 12.0));
            println!("  baking  {}", most(12.0, 14.7));
            println!("  after   {}", most(14.7, 16.5));
        }
    }

    /// A swipe on, one back and three at once, drawn as the kiosk does: each
    /// ends where it should, and never draws a whole sky in one frame. Prints
    /// the slowest frame; with `LENS_PREVIEW_DIR`, a picture every half
    /// second.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn a_swipe_runs_time_on_and_back() {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let dir = std::env::var_os("LENS_PREVIEW_DIR").map(std::path::PathBuf::from);
        let seed = 11;
        // By day, between two others of it.
        let stop = (30..2000)
            .find(|&k| {
                let by_day = |k| part_of_day(middle_of(k)) & (MORNING | MIDDAY | AFTERNOON) != 0;
                Porthole::condition_of(seed, k) == Condition::TradeWinds
                    && (k - 1..=k + 1).all(by_day)
            })
            .expect("trade winds");
        for (name, legs, lands) in [("on", 1, 1), ("back", -1, -1), ("three", 3, 3)] {
            let mut scene = Porthole::new(&gpu).expect("a porthole");
            // Its sky drawn at the stop's start, as on any voyage.
            let begins = scene.seconds_for(stop as f64 * HOLD, seed);
            scene.frame_at(&gpu, begins, seed);
            let start = begins + 30.0;
            let mut slowest = (0.0f64, 0.0);
            let mut frame = 0;
            loop {
                if frame == 30 {
                    scene.travel(legs);
                }
                let begun = std::time::Instant::now();
                let mut params = scene.params(start + frame as f64 / 60.0, seed);
                scene.draw(&gpu, &mut params, 0).expect("a frame");
                gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
                let ms = begun.elapsed().as_secs_f64() * 1e3;
                if frame > 12 && ms > slowest.0 {
                    slowest = (ms, scene.clock - stop as f64 * HOLD);
                }
                if let Some(dir) = dir.as_ref().filter(|_| frame % 30 == 0) {
                    let path = dir.join(format!("swipe-{name}-{:02}.png", frame / 30));
                    let pixels = scene.lens.read_back(&gpu, 0);
                    let kind = image::ExtendedColorType::Rgba8;
                    image::save_buffer(&path, &pixels, SIZE, SIZE, kind).expect("a picture");
                }
                if frame > 30 && !scene.passage.under_way() {
                    break;
                }
                frame += 1;
                assert!(frame < 1800, "{name} never arrived");
            }
            println!(
                "{name}: {:.1} s, slowest frame {:.2} ms at {:.1} s",
                (frame - 30) as f64 / 60.0,
                slowest.0,
                slowest.1
            );
            assert_eq!(scene.stop, stop + lands, "{name}");
        }
    }

    /// Forty seconds of a hurricane, every frame of it: prints the slowest and
    /// how many are over 14 ms; with `LENS_PREVIEW_DIR`, four pictures a second.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn a_hurricane_ridden_out() {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let dir = std::env::var_os("LENS_PREVIEW_DIR").map(std::path::PathBuf::from);
        let seed = 11;
        let stop = (1..2000)
            .find(|&k| Porthole::condition_of(seed, k) == Condition::Hurricane)
            .expect("a hurricane");
        let mut scene = Porthole::new(&gpu).expect("a porthole");
        let start = scene.seconds_for(stop as f64 * HOLD + 12.0, seed);
        let mut took = Vec::new();
        for frame in 0..40 * 60 {
            let begun = std::time::Instant::now();
            let mut params = scene.params(start + frame as f64 / 60.0, seed);
            scene.draw(&gpu, &mut params, 0).expect("a frame");
            gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
            // The first ones draw the sky.
            if frame > 60 {
                took.push((begun.elapsed().as_secs_f64() * 1e3, frame, params.green[0]));
            }
            if let Some(dir) = dir.as_ref().filter(|_| frame % 15 == 0) {
                let path = dir.join(format!("ride-{:03}.png", frame / 15));
                let pixels = scene.lens.read_back(&gpu, 0);
                let kind = image::ExtendedColorType::Rgba8;
                image::save_buffer(&path, &pixels, SIZE, SIZE, kind).expect("a picture");
            }
        }
        took.sort_by(|a, b| b.0.total_cmp(&a.0));
        let slow = took.iter().filter(|t| t.0 > 14.0).count();
        let middle = took[took.len() / 2].0;
        println!("median {middle:.2} ms, {slow} of {} over 14 ms", took.len());
        for (ms, frame, line) in &took[..5] {
            println!(
                "{ms:.2} ms at {:.1} s, the water at {line:.2}",
                *frame as f64 / 60.0
            );
        }
    }

    /// Every weather made a scene of, off a coast and with as much happening
    /// as can be: each begins at a stop's start in its weather, and is drawn
    /// with pipelines that are there. Prints what its frames take; with
    /// `LENS_PREVIEW_DIR`, a picture of each.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn a_scene_of_every_weather() {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let dir = std::env::var_os("LENS_PREVIEW_DIR").map(std::path::PathBuf::from);
        let seed = 11;
        let mut porthole = Porthole::new(&gpu).expect("a porthole");
        let mut pages = scene::Pages::default();
        let mut seconds = 0.0;
        porthole.params(seconds, seed);
        for (k, weather) in WEATHERS.iter().enumerate() {
            let before = porthole.stop;
            pages.scene.choose(1, k + 1);
            pages.scene.choose(2, 2 + k % Coast::ALL.len());
            pages.scene.choose(4, 3);
            pages.show(true);
            porthole.configure(&pages.drawn());
            let mut took = Vec::new();
            for frame in 0..220 {
                // On through the stop by leaps, a few frames at each: the one
                // after a leap draws the whole sky again.
                let leap = frame >= 60 && frame % 4 == 0;
                seconds += if leap { 2.2 } else { 1.0 / 60.0 };
                let begun = std::time::Instant::now();
                let mut params = porthole.params(seconds, seed);
                porthole.draw(&gpu, &mut params, 0).expect("a frame");
                gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
                assert_eq!(porthole.stop, before + 1);
                assert_eq!(porthole.condition, weather.condition);
                assert!(porthole.coast.is_some());
                // The first ones draw the sky.
                if frame >= 60 && !leap {
                    took.push(begun.elapsed().as_secs_f64() * 1e3);
                }
                if let Some(dir) = dir.as_ref().filter(|_| frame == 130) {
                    let path = dir.join(format!("scene-{k:02}.png"));
                    let pixels = porthole.lens.read_back(&gpu, 0);
                    let kind = image::ExtendedColorType::Rgba8;
                    image::save_buffer(&path, &pixels, SIZE, SIZE, kind).expect("a picture");
                }
            }
            took.sort_by(f64::total_cmp);
            println!(
                "{:6.2} ms at the most, {:5.2} ms at most of 19 in 20, {:5.2} ms mostly: {}, {} sights",
                took[took.len() - 1],
                took[took.len() * 19 / 20],
                took[took.len() / 2],
                weather.name,
                porthole.planned.len()
            );
        }
        assert_eq!(porthole.unmade, 0);
        // Back to the voyage, at a new stop of its own.
        let stop = porthole.stop;
        pages.show(false);
        porthole.configure(&pages.drawn());
        porthole.params(seconds + 0.1, seed);
        assert_eq!(porthole.stop, stop + 1);
        assert_eq!(porthole.condition, Porthole::condition_of(seed, stop + 1));
    }

    /// Every coast by day and by night, and the lighthouse in a calm and a
    /// rough sea, to `LENS_PREVIEW_DIR`; and what a frame of each takes.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn every_coast() {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let dir = std::env::var_os("LENS_PREVIEW_DIR").map(std::path::PathBuf::from);
        let only = std::env::var("LENS_STEPS").unwrap_or_default();
        let seed = 11;
        let mut scene = Porthole::new(&gpu).expect("a porthole");
        let mut shoot = |name: String, clock: f64| {
            if !only.split('|').any(|w| name.contains(w)) {
                return;
            }
            let at = scene.seconds_for(clock, seed);
            let pixels = scene.frame_at(&gpu, at, seed);
            let mut took: Vec<f64> = (0..12)
                .map(|k| {
                    let begun = std::time::Instant::now();
                    let mut params = scene.params(at + (k + 1) as f64 / 60.0, seed);
                    scene.draw(&gpu, &mut params, 0).expect("a frame");
                    gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
                    begun.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            took.sort_by(f64::total_cmp);
            println!("{name}: {:.2} ms", took[6]);
            if let Some(dir) = &dir {
                let path = dir.join(format!("{}.png", name.replace(' ', "-")));
                let kind = image::ExtendedColorType::Rgba8;
                image::save_buffer(&path, &pixels, SIZE, SIZE, kind).expect("a picture");
            }
        };
        for coast in Coast::ALL {
            for night in [false, true] {
                let mut stops = (1..20_000).filter(|&k| {
                    Porthole::coast_of(seed, k) == Some(coast)
                        && (part_of_day(middle_of(k)) == NIGHT) == night
                });
                for n in 0..2 {
                    if let Some(stop) = stops.next() {
                        let when = if night { "night" } else { "day" };
                        shoot(format!("{coast:?} {when} {n}"), (stop as f64 + 0.5) * HOLD);
                    }
                }
            }
        }
        for condition in [
            Condition::Landfall,
            Condition::Gale,
            Condition::Thunderstorm,
        ] {
            let stop = (1..40_000).find(|&k| {
                Porthole::condition_of(seed, k) == condition
                    && Porthole::sights_of(seed, k, Hours::default(), &Showings::default())
                        .0
                        .iter()
                        .any(|p| {
                            let half = 0.5 * HOLD as f32;
                            p.sight == sights::Sight::Lighthouse
                                && p.start + 10.0 < half
                                && p.start + p.length > half + 10.0
                        })
            });
            if let Some(stop) = stop {
                // As its beam comes round, over the ship and on.
                let turned = ((stop as f64 + 0.5) * HOLD / 9.0).ceil();
                for (k, turn) in [0.30, 0.40, 0.48, 0.58].into_iter().enumerate() {
                    shoot(
                        format!("Lighthouse {condition:?} {k}"),
                        (turned + turn) * 9.0,
                    );
                }
            }
        }
    }

    /// Every weather with each of its kinds of cloud, to `LENS_PREVIEW_DIR`,
    /// and how long the longest frame of its sky's bake takes.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn every_sky() {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let dir = std::env::var_os("LENS_PREVIEW_DIR").map(std::path::PathBuf::from);
        let only = std::env::var("LENS_STEPS").unwrap_or_default();
        let seed = 11;
        let mut scene = Porthole::new(&gpu).expect("a porthole");
        for weather in &WEATHERS {
            for &clouds in weather.clouds {
                let name = format!("{} {clouds:?}", weather.name);
                if !only.split('|').any(|w| name.contains(w)) {
                    continue;
                }
                let stop = (1..20_000)
                    .find(|&k| {
                        Porthole::condition_of(seed, k) == weather.condition
                            && Porthole::clouds_of(seed, k, Hours::default()) == clouds
                            // In the light, if it ever is.
                            && (weather.when == NIGHT || part_of_day(middle_of(k)) != NIGHT)
                    })
                    .expect("a stop with them");
                let start = scene.seconds_for(stop as f64 * HOLD, seed);
                scene.frame_at(&gpu, start - 30.0, seed);
                scene.strips = [None; 2];
                scene.arrived = Some(stop);
                let mut took = Vec::new();
                for k in 0..28 {
                    let begun = std::time::Instant::now();
                    let mut params = scene.params(start + 0.001 + k as f64 / 60.0, seed);
                    scene.draw(&gpu, &mut params, 0).expect("a frame");
                    gpu.device.poll(wgpu::PollType::wait_indefinitely()).ok();
                    took.push(begun.elapsed().as_secs_f64() * 1e3);
                }
                let slowest = took.iter().copied().fold(0.0, f64::max);
                let each: Vec<_> = took.iter().map(|ms| format!("{ms:.0}")).collect();
                println!("{name}: slowest {slowest:.1} ms of {}", each.join(" "));
                let pixels = scene.frame_at(&gpu, start + 50.0, seed);
                if let Some(dir) = &dir {
                    let path = dir.join(format!("{}.png", name.replace(' ', "-")));
                    let kind = image::ExtendedColorType::Rgba8;
                    image::save_buffer(&path, &pixels, SIZE, SIZE, kind).expect("a picture");
                }
            }
        }
    }

    /// The Milky Way is kept as it was drawn, and a blank one, read back
    /// before it was, is drawn and kept again.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn the_milky_way_is_kept_as_drawn() {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let scene = Porthole::new(&gpu).expect("a porthole");
        let file = std::env::temp_dir().join(format!("porthole-galaxy-{}", std::process::id()));
        let params: Params = bytemuck::Zeroable::zeroed();
        let bake = || {
            scene
                .lens
                .bake_kept(&gpu, bytemuck::bytes_of(&params), 3, Some(&file));
            std::fs::read(&file).expect("a kept bake")
        };
        let drawn = bake();
        assert!(drawn.iter().any(|&b| b != 0), "a blank Milky Way");
        std::fs::write(&file, vec![0u8; drawn.len()]).expect("a blank file");
        assert!(bake() == drawn, "the blank file was not replaced");
        std::fs::remove_file(&file).ok();
    }

    #[test]
    #[ignore = "needs a GPU adapter"]
    fn every_pipeline_comes_up() {
        let pipelines = Pipeline::all();
        let mut seen = vec![false; pipelines.len()];
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let mut scene = Porthole::new(&gpu).expect("a porthole");
        // Enough voyages for every condition to come at every hour it can.
        for seed in 0..8 {
            let start = scene.seconds_for(0.0, seed);
            for k in 0..(3.0 * DAY) as usize * 4 {
                let clock = k as f64 * 0.25;
                let stop = (clock / HOLD).floor();
                // As the ship arrives at once, and out of the stop before.
                for fresh in [true, false] {
                    if fresh && clock - stop * HOLD >= f64::from(MIST_OUT) {
                        continue;
                    }
                    scene.arrived = fresh.then_some(stop as i64);
                    scene.params(start + clock, seed);
                    seen[scene.pipeline] = true;
                }
            }
        }
        // Some come rarely: the stops of more voyages whose weather has any
        // left.
        for seed in 8..400 {
            let left = |condition| {
                let mut all = pipelines.iter().zip(&seen);
                all.any(|(p, s)| !s && p.condition == condition)
            };
            let stops: Vec<i64> = (0..(3.0 * DAY / HOLD) as i64)
                .filter(|&k| left(Porthole::condition_of(seed, k)))
                .collect();
            if seen.iter().all(|s| *s) {
                break;
            }
            let start = scene.seconds_for(0.0, seed);
            for stop in stops {
                for k in 0..HOLD as usize {
                    scene.params(start + stop as f64 * HOLD + k as f64 + 0.5, seed);
                    seen[scene.pipeline] = true;
                }
            }
        }
        assert_eq!(scene.unmade, 0, "frames wanted pipelines not made");
        let missing: Vec<_> = pipelines.iter().zip(&seen).filter(|(_, s)| !**s).collect();
        assert!(missing.is_empty(), "never drawn: {missing:?}");
    }

    #[test]
    fn the_glass_point_is_where_the_ray_goes() {
        let view = [0.1f32.cos(), 0.1f32.sin(), 0.2f32.cos(), 0.2f32.sin()];
        for p in [[0.0, 0.0], [0.6, -0.3], [-0.8, 0.5]] {
            let back = glass_point(ray(p, view), view).expect("ahead");
            assert!((back[0] - p[0]).abs() < 1e-4 && (back[1] - p[1]).abs() < 1e-4);
        }
        assert!(glass_point([0.0, 0.0, -1.0], view).is_none());
    }

    /// Every season comes round, a day of it at a time; a season set stays; and
    /// what is a season's own keeps to it.
    #[test]
    fn the_seasons_have_their_weather() {
        let day = (DAY / HOLD) as i64;
        let own = Hours::default();
        let year: Vec<Season> = (0..4).map(|d| own.season(7, d * day)).collect();
        assert!(SEASONS.iter().all(|s| year.contains(s)), "{year:?}");
        assert_eq!(own.season(7, 0), own.season(7, day - 1));
        assert_eq!(own.season(7, 0), own.season(7, 4 * day));
        assert_ne!(own.season(7, -1), own.season(7, 0));
        for (set, season) in [
            (settings::Year::Summer, Season::Summer),
            (settings::Year::Winter, Season::Winter),
        ] {
            for time in [Time::Auto, Time::Noon, Time::Night] {
                let hours = Hours::new(time).in_year(set);
                for stop in -40..200 {
                    assert_eq!(hours.season(3, stop), season);
                    let c = Porthole::condition_in(3, stop, hours);
                    let part = part_of_day(middle_of(hours.of(stop)));
                    assert!(c.comes(season, part), "{season:?} {time:?} {c:?}");
                }
            }
        }
        assert_eq!(Condition::Snow.seasons(), Season::Winter.bit());
        assert_eq!(Condition::Hurricane.seasons() & Season::Winter.bit(), 0);
    }

    #[test]
    fn the_weather_suits_the_hour_and_changes() {
        for seed in 0..4 {
            let mut last = None;
            for stop in 0..(DAY / HOLD) as i64 * 3 {
                let c = Porthole::condition_of(seed, stop);
                let f = ((stop as f64 + 0.5) * HOLD / DAY).rem_euclid(1.0) as f32;
                let season = Hours::default().season(seed, stop);
                assert!(c.comes(season, part_of_day(f)), "{c:?} at {f}, {season:?}");
                assert_ne!(Some(c), last, "seed {seed} stop {stop}");
                last = Some(c);
            }
        }
    }

    #[test]
    fn the_sun_rises_and_sets_and_the_moon_takes_the_night() {
        assert!(sun_at(0.0).1 < 0.0);
        assert!(sun_at(0.4).1 > 0.5);
        assert!(sun_at(0.9).1 < 0.0);
        assert!(moon_at(0.9).1 > 0.3);
        assert!(moon_at(0.4).1 < 0.0);
        // Each in the middle of a stop, for all of it to be in one.
        for f in [SUNRISE, SUNSET] {
            let stops = f64::from(f) * DAY / HOLD;
            assert!((stops.fract() - 0.5).abs() < 1e-3, "{stops}");
        }
        // Continuous through sunrise and sunset.
        for f in [SUNRISE, SUNSET] {
            let a = direction(sun_at(f - 1e-4).0, sun_at(f - 1e-4).1);
            let b = direction(sun_at(f + 1e-4).0, sun_at(f + 1e-4).1);
            assert!((0..3).all(|i| (a[i] - b[i]).abs() < 0.01), "{f}");
        }
        assert_eq!(ship_time(SUNRISE), "06:00");
        assert_eq!(ship_time(SUNSET), "20:00");
    }

    /// A lightning storm has many times a thunderstorm's bolts, but its clouds
    /// flash no more than thrice a second, and with lightning set off never.
    #[test]
    fn a_lightning_storm_is_wild_but_safe() {
        let count = |wild: bool, often: Often| {
            let dice = Dice::new(5);
            let (mut bolts, mut flashes, mut last) = (0, Vec::new(), 0.0);
            let mut seeds = Vec::new();
            for k in 0..(HOLD * 100.0) as usize {
                let t = k as f32 / 100.0;
                let gale = Gale::at(t, &dice, Often::Normal, often, wild);
                for bolt in gale.bolts.iter().filter(|b| b.bright > 0.0) {
                    let which = (bolt.seed, bolt.top[0].to_bits());
                    if !seeds.contains(&which) {
                        seeds.push(which);
                        bolts += 1;
                    }
                }
                if gale.flash > last {
                    flashes.push(t);
                }
                last = gale.flash;
            }
            for four in flashes.windows(4) {
                assert!(
                    four[3] - four[0] > 1.0,
                    "four flashes in a second at {}",
                    four[0]
                );
            }
            bolts
        };
        let (usual, wild) = (count(false, Often::Normal), count(true, Often::Normal));
        assert!(usual >= 5 && wild > 6 * usual, "{usual} and {wild} bolts");
        assert!(count(true, Often::Frequent) > wild);
        assert_eq!(count(true, Often::Off), 0);
    }

    /// A strike's bolts come one after another, at odd times apart, each at
    /// its brightest as it comes.
    #[test]
    fn a_strikes_bolts_are_staggered() {
        let dice = Dice::new(5);
        let mut seen: Vec<(u32, u32)> = Vec::new();
        let mut came = Vec::new();
        for k in 0..(HOLD * 200.0) as usize {
            let t = k as f32 / 200.0;
            let gale = Gale::at(t, &dice, Often::Normal, Often::Normal, true);
            for bolt in gale.bolts.iter().filter(|b| b.bright > 0.0) {
                let which = (bolt.seed.to_bits(), bolt.top[0].to_bits());
                if !seen.contains(&which) {
                    assert!(bolt.bright > 0.9, "{} at {t}", bolt.bright);
                    seen.push(which);
                    came.push(t);
                }
            }
        }
        let apart: Vec<f32> = came.windows(2).map(|w| w[1] - w[0]).collect();
        // Two strikes' may meet by chance, a strike's own never.
        let together = apart.iter().filter(|&&a| a < 0.004).count();
        assert!(together * 20 < came.len(), "{together} of {}", came.len());
        let close = apart.iter().filter(|a| (0.05..0.4).contains(*a));
        assert!(close.count() * 4 > came.len());
    }

    /// The hurricane's ship dips under every so often and comes up again, as
    /// often as set, and the water never jumps.
    #[test]
    fn the_hurricane_dips_and_comes_up() {
        let dips = |often: Often| {
            let (mut dips, mut under, mut last) = (0, 0, Ride::at(500.0, often).line);
            let steps = 60 * 600;
            for k in 1..steps {
                let line = Ride::at(500.0 + k as f64 / 60.0, often).line;
                assert!((line - last).abs() < 0.3, "{last} to {line}");
                dips += usize::from(line > 0.0 && last <= 0.0);
                under += usize::from(line > 0.0);
                last = line;
            }
            assert!(under * 3 < steps, "{often:?}: under too long");
            dips
        };
        assert_eq!(dips(Often::Off), 0);
        let (rare, normal, often) = (
            dips(Often::Rare),
            dips(Often::Normal),
            dips(Often::Frequent),
        );
        assert!((40..75).contains(&normal), "{normal} dips");
        assert!(rare < normal && normal < often, "{rare} {normal} {often}");
    }

    /// From a trough the seas ahead hide some of those behind, never all; and
    /// from high over a flat sea none is hidden.
    #[test]
    fn nearer_seas_hide_further_ones() {
        let count = |ride: &Ride| -> u32 {
            let (hidden, _) = ride.hidden();
            hidden.iter().flatten().map(|b| b.count_ones()).sum()
        };
        let mut most = 0;
        for k in 0..200 {
            let mut ride = Ride::at(700.0 + k as f64 * 0.7, Often::Normal);
            most = most.max(count(&ride));
            ride.seas.iter_mut().for_each(|s| s[3] = 0.0);
            ride.eye = 9.0;
            assert_eq!(count(&ride), 0);
        }
        assert!((200..PATCHES).contains(&most), "{most} hidden");
    }

    /// The rim never cuts the moon, however far the ship rolls.
    #[test]
    fn the_moon_stays_whole_in_the_window() {
        for w in &WEATHERS {
            let roll = w.roll.to_radians();
            for f in (0..2000).map(|k| k as f32 / 2000.0) {
                let (bearing, elevation) = moon_at(f);
                if !Pipeline::sky(w.condition, f).1 || elevation < 0.0 {
                    continue;
                }
                for pitch in [0.1 - roll, 0.1 + roll] {
                    let view = [1.0, 0.0, pitch.cos(), pitch.sin()];
                    let [x, y] = glass_point(direction(bearing, elevation), view).expect("ahead");
                    let out = (x * x + y * y).sqrt();
                    assert!(out < 0.9, "{} at {f}: {out}", w.name);
                }
            }
        }
    }

    /// The benchmark times every pipeline and every sight, each once.
    #[test]
    #[ignore = "needs a GPU adapter"]
    fn the_benchmark_leaves_nothing_out() {
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let mut scene = Porthole::new(&gpu).expect("a porthole");
        let seed = crate::diagnostics::SEED;
        scene.params(0.0, seed);
        let begun = std::time::Instant::now();
        let mut seen = vec![false; scene.pipelines.len()];
        let mut labels = Vec::new();
        let mut sights = 0;
        while let Some((label, at)) = scene.diagnose(labels.len()) {
            if labels.is_empty() {
                println!("planned in {:.2} s", begun.elapsed().as_secs_f32());
            }
            let kind = scene.forced.is_some();
            scene.params(at.expect("a clock"), seed);
            seen[scene.pipeline] = true;
            println!("{label}: {} shapes", scene.drawn.len());
            sights += usize::from(kind);
            assert!(!labels.contains(&label), "{label} twice");
            labels.push(label);
        }
        println!("{} steps", labels.len());
        assert_eq!(sights, sights::PREVIEWS.len());
        let missing: Vec<_> = scene
            .pipelines
            .iter()
            .zip(&seen)
            .filter(|(_, s)| !**s)
            .collect();
        assert!(missing.is_empty(), "never timed: {missing:?}");
    }

    /// Frames of every condition and through a day, to `LENS_PREVIEW_DIR`.
    #[test]
    #[ignore = "writes design previews; set LENS_PREVIEW_DIR"]
    fn previews() {
        let Ok(dir) = std::env::var("LENS_PREVIEW_DIR") else {
            return;
        };
        let gpu = crate::gpu::headless().expect("a GPU adapter");
        let mut scene = Porthole::new(&gpu).expect("a porthole");
        let seed = 5;
        let save = |name: String, pixels: Vec<u8>| {
            let path = std::path::Path::new(&dir).join(format!("porthole-{name}.png"));
            image::save_buffer(&path, &pixels, SIZE, SIZE, image::ExtendedColorType::Rgba8)
                .expect("a preview image");
        };
        for (i, weather) in WEATHERS.iter().enumerate() {
            let pixels = Porthole::render_condition(weather.name, seed);
            let name = weather.name.to_lowercase().replace(' ', "-");
            save(format!("{i}-{name}"), pixels);
        }
        // The gale's green water and lightning, by day and by night.
        for (k, stop) in (0..(DAY / HOLD) as i64 * 8)
            .filter(|&k| Porthole::condition_of(seed, k) == Condition::Gale)
            .take(3)
            .enumerate()
        {
            let dice = Dice::new(seed ^ (stop as u64).wrapping_mul(0x5851_f42d));
            let moments = (0..2000).map(|i| i as f32 * 0.05);
            let green = moments.clone().find(|&t| {
                let g = Gale::at(t, &dice, Often::Normal, Often::Normal, false).green;
                g.0 > 0.2 && g.1 < 1.5
            });
            let struck = |t: f32| Gale::at(t, &dice, Often::Normal, Often::Normal, false);
            let bolt = moments.clone().find(|&t| struck(t).bolts[0].bright > 0.9);
            for (what, at) in [("green", green), ("bolt", bolt)] {
                if let Some(at) = at {
                    let seconds = scene.seconds_for(stop as f64 * HOLD + at as f64, seed);
                    save(
                        format!("gale-{what}-{k}"),
                        scene.frame_at(&gpu, seconds, seed),
                    );
                }
            }
        }
        // The lightning storm, by day and by night, as it strikes hardest.
        for (k, stop) in (0..(DAY / HOLD) as i64 * 40)
            .filter(|&k| Porthole::condition_of(seed, k) == Condition::LightningStorm)
            .take(4)
            .enumerate()
        {
            let dice = Dice::new(seed ^ (stop as u64).wrapping_mul(0x5851_f42d));
            let light = |t: f32| -> f32 {
                let gale = Gale::at(t, &dice, Often::Normal, Often::Normal, true);
                gale.bolts.iter().map(|b| b.bright + b.branches).sum()
            };
            let moments = (300..900).map(|i| i as f32 * 0.1);
            if let Some(at) = moments.max_by(|&a, &b| light(a).total_cmp(&light(b))) {
                let seconds = scene.seconds_for(stop as f64 * HOLD + at as f64, seed);
                save(format!("wild-{k}"), scene.frame_at(&gpu, seconds, seed));
            }
        }
        // Fog at night: the lighthouse's beam across the ship, and its lamp
        // turned to it.
        if let Some(stop) = (0..(DAY / HOLD) as i64 * 8).find(|&k| {
            let f = ((k as f64 + 0.5) * HOLD / DAY).rem_euclid(1.0) as f32;
            Porthole::condition_of(seed, k) == Condition::Fog && part_of_day(f) == NIGHT
        }) {
            let start = (stop as f64 * HOLD / 12.0).ceil() * 12.0 + 24.0;
            for (what, turn) in [("beam", 0.25), ("lamp", 0.0)] {
                let seconds = scene.seconds_for(start + turn * 12.0, seed);
                save(format!("fog-{what}"), scene.frame_at(&gpu, seconds, seed));
            }
        }
        // The aurora over the ice.
        if let Some(stop) = (0..(DAY / HOLD) as i64 * 16).find(|&k| {
            let f = ((k as f64 + 0.5) * HOLD / DAY).rem_euclid(1.0) as f32;
            Porthole::condition_of(seed, k) == Condition::HighLatitude && part_of_day(f) == NIGHT
        }) {
            let seconds = scene.seconds_for(stop as f64 * HOLD + 50.0, seed);
            save("aurora".into(), scene.frame_at(&gpu, seconds, seed));
        }
        // An arrival by day: the glass hidden as the sky is baked, and
        // clearing.
        for (k, at) in [0.2, 1.4, 2.4, 3.6].into_iter().enumerate() {
            let seconds = scene.seconds_for(7.0 * HOLD + at, seed);
            scene.arrived = Some(7);
            save(format!("mist-{k}"), scene.frame_at(&gpu, seconds, seed));
        }
        // Each sight, forced in a stop that suits it, at a moment it shows:
        // the first frame from a little into the stop that draws it.
        for preview in &sights::PREVIEWS {
            if let Some(clock) = scene.sight_at(seed, preview) {
                let seconds = scene.seconds_for(clock, seed);
                save(
                    format!("sight-{}", preview.name),
                    scene.frame_at(&gpu, seconds, seed),
                );
            }
        }
        scene.forced = None;
        scene.planned_for = None;
        // Through a day, every twentieth of it, clear of the mist.
        for k in 0..20 {
            let seconds = scene.seconds_for(k as f64 * DAY / 20.0 + 46.0, seed);
            let pixels = scene.frame_at(&gpu, seconds, seed);
            save(format!("day-{k:02}"), pixels);
        }
    }
}
