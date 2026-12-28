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
use crate::solar::Hud;
use crate::visuals::Visual;

pub use crate::lens::SIZE;

/// The shader, after the shared prelude.
pub const SHADER: &str = concat!(
    include_str!("shaders/lens/prelude.wgsl"),
    include_str!("shaders/lens/porthole.wgsl")
);

/// Seconds in a day.
const DAY: f64 = 1800.0;
/// Seconds the weather holds before it changes.
const HOLD: f64 = 100.0;
/// The glass's radius in pixels: just inside the panel.
const FIELD: f32 = 520.0;
/// The tangent of half the field of view across the glass: 30°.
const LENS: f32 = 0.577;
/// The eye's height over the sea, in metres.
const EYE: f32 = 4.0;
/// The baked texture: the cloud strip over 512 rows, the tiles below
/// (`BAKE_SIZE` in the shader).
const BAKE: [u32; 2] = [1024, 768];
/// The cloud strip's span in azimuth, radians, wider than the view's 60°
/// so the clouds can drift a while before it is baked again.
const STRIP: f32 = 1.9;
/// How far the clouds may drift from the strip's middle before it is.
const DRIFT: f32 = 0.38;
/// The sine of the highest elevation the strip holds.
const STRIP_TOP: f32 = 0.72;

/// The uniform block (`Params` in the shader).
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Params {
    frame: [f32; 4],
    view: [f32; 4],
    sun: [f32; 4],
    sun_light: [f32; 4],
    moon: [f32; 4],
    moon_light: [f32; 4],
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
    waves: [f32; 4],
    wave_shift: [f32; 4],
    glint: [f32; 4],
    foam: [f32; 4],
}

/// The parts of the day, as bits, for which conditions suit which.
const DAWN: u8 = 1;
const MORNING: u8 = 2;
const MIDDAY: u8 = 4;
const AFTERNOON: u8 = 8;
const DUSK: u8 = 16;
const NIGHT: u8 = 32;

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

/// When the sun rises and sets, as fractions of the day.
const SUNRISE: f32 = 0.05;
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
/// morning, a little to the right.
fn moon_at(f: f32) -> (f32, f32) {
    use std::f32::consts::PI;
    let n = (f - 0.72).rem_euclid(1.0) / 0.42;
    if n <= 1.0 {
        (-0.35 + 0.75 * n, 0.65 * (PI * n).sin())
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
}

/// What a condition is like.
struct Weather {
    condition: Condition,
    name: &'static str,
    what: &'static str,
    /// The parts of the day it comes in.
    when: u8,
    /// Cloud cover, 0..1; the clouds' scale and kind (0 cumulus, 1 stratus,
    /// 2 torn); how much they dim the light.
    cover: f32,
    cloud_scale: f32,
    cloud_kind: f32,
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
}

const WEATHERS: [Weather; 8] = [
    Weather {
        condition: Condition::CalmDawn,
        name: "Calm dawn",
        what: "A long glassy swell",
        when: DAWN,
        cover: 0.3,
        cloud_scale: 2.4,
        cloud_kind: 1.0,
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
    },
    Weather {
        condition: Condition::TradeWinds,
        name: "Trade winds",
        what: "Fair-weather cumulus",
        when: MORNING | MIDDAY | AFTERNOON,
        cover: 0.36,
        cloud_scale: 3.0,
        cloud_kind: 0.0,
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
        breaking: 1.3,
    },
    Weather {
        condition: Condition::Squall,
        name: "Squall",
        what: "A grey wall coming in",
        when: MIDDAY | AFTERNOON,
        cover: 0.82,
        cloud_scale: 1.2,
        cloud_kind: 0.0,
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
        breaking: 1.3,
    },
    Weather {
        condition: Condition::Gale,
        name: "Gale",
        what: "Torn cloud and breaking seas",
        when: MIDDAY | AFTERNOON | NIGHT,
        cover: 0.95,
        cloud_scale: 1.0,
        cloud_kind: 2.0,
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
        waves: [4.0, 0.6, 40.0, 7.0],
        smooth: 200.0,
        breaking: 1.18,
    },
    Weather {
        condition: Condition::Fog,
        name: "Fog",
        what: "The sea fades within a cable",
        when: DAWN | MORNING | NIGHT,
        cover: 1.0,
        cloud_scale: 0.8,
        cloud_kind: 1.0,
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
    },
    Weather {
        condition: Condition::MoonlitNight,
        name: "Moonlit night",
        what: "Stars to the horizon",
        when: NIGHT,
        cover: 0.18,
        cloud_scale: 2.2,
        cloud_kind: 0.0,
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
        breaking: 1.55,
    },
    Weather {
        condition: Condition::HighLatitude,
        name: "High latitude",
        what: "Cold, clear, a low sun",
        when: MORNING | MIDDAY | AFTERNOON | DUSK | NIGHT,
        cover: 0.3,
        cloud_scale: 2.0,
        cloud_kind: 1.0,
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
        breaking: 1.5,
    },
    Weather {
        condition: Condition::Landfall,
        name: "Sunset landfall",
        what: "An island against the sky",
        when: DUSK,
        cover: 0.3,
        cloud_scale: 3.0,
        cloud_kind: 0.0,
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
        breaking: 1.55,
    },
];

impl Condition {
    /// The pipeline it is drawn with, as `CONDITION` in the shader.
    fn index(self) -> usize {
        self as usize
    }

    fn weather(self) -> &'static Weather {
        &WEATHERS[self.index()]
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
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

fn scale3(a: [f32; 3], k: f32) -> [f32; 3] {
    a.map(|v| v * k)
}

fn grey(a: [f32; 3]) -> [f32; 3] {
    let l = 0.3 * a[0] + 0.55 * a[1] + 0.15 * a[2];
    [l * 0.92, l * 0.95, l]
}

impl Light {
    /// The sky with the sun at elevation `sun` and the moon at `moon`
    /// (radians) under `weather`.
    fn new(sun: f32, moon: f32, weather: &Weather) -> Self {
        let s = sun.sin();
        let day = smooth(-0.12, 0.2, s);
        // Twilight: the sun near the horizon, either side.
        let twilight = (-(s / 0.14).powi(2)).exp() * smooth(-0.2, -0.04, s);
        let night_zenith = [0.0022, 0.0035, 0.009];
        let night_horizon = [0.005, 0.007, 0.014];
        let mut zenith = mix3(night_zenith, [0.07, 0.18, 0.5], day);
        let mut horizon = mix3(night_horizon, [0.42, 0.56, 0.75], day);
        zenith = mix3(zenith, [0.05, 0.06, 0.16], twilight * 0.7);
        horizon = mix3(horizon, [0.62, 0.36, 0.26], twilight * 0.85);
        // The moon lights the night a little.
        let moonlit = smooth(-0.05, 0.3, moon.sin()) * (1.0 - day);
        zenith = mix3(zenith, [0.006, 0.01, 0.024], moonlit * 0.6);
        horizon = mix3(horizon, [0.012, 0.016, 0.03], moonlit * 0.6);
        let low = 1.0 - smooth(0.0, 0.35, s);
        let mut glow = mix3([0.4, 0.36, 0.3], [1.0, 0.45, 0.16], low);
        glow = scale3(glow, smooth(-0.15, 0.02, s) * (0.35 + 0.65 * low));
        let sun_colour = scale3(
            mix3([1.0, 0.42, 0.14], [1.0, 0.92, 0.82], smooth(0.0, 0.3, s)),
            40.0 * smooth(-0.02, 0.02, s),
        );
        let moon_colour = [0.55, 0.57, 0.6];
        let mut cloud_lit = mix3([0.035, 0.04, 0.05], [0.95, 0.93, 0.9], day);
        cloud_lit = mix3(cloud_lit, [1.0, 0.5, 0.3], twilight * 0.9 + low * day * 0.4);
        let mut cloud_shade = mix3([0.006, 0.008, 0.013], [0.42, 0.47, 0.56], day);
        cloud_shade = mix3(cloud_shade, [0.28, 0.2, 0.28], twilight * 0.7);
        // Cloud over everything: greyer, darker, the sun's glow damped.
        let o = weather.overcast;
        if o > 0.0 {
            zenith = mix3(zenith, scale3(grey(horizon), 0.75), o);
            horizon = mix3(horizon, scale3(grey(horizon), 0.8), o);
            glow = scale3(glow, 1.0 - 0.85 * o);
            cloud_lit = mix3(cloud_lit, scale3(grey(cloud_lit), 0.6), o);
            cloud_shade = mix3(cloud_shade, scale3(grey(cloud_shade), 0.55), o);
        }
        horizon = [0, 1, 2].map(|i| horizon[i] * weather.haze[i]);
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
        }
    }
}

/// The scene.
pub struct Porthole {
    lens: Lens,
    /// The visit's seed, and what to add to the app's clock for the
    /// voyage's (where its day starts, and the swipes' jumps).
    seed: Option<u64>,
    shift: f64,
    /// Swipes not yet taken up by a frame.
    pending: i32,
    /// The stop shown and its condition; the clouds' strip as last baked:
    /// for which visit and stop, and how far the clouds had drifted.
    stop: i64,
    condition: Condition,
    baked: Option<(u64, i64, f32)>,
    /// The voyage's clock and course, for the HUD.
    clock: f64,
    course: f32,
    origin: [f32; 2],
}

impl Porthole {
    pub fn new(gpu: &Graphics) -> Result<Self> {
        let constants: Vec<[(&str, f64); 1]> = WEATHERS
            .iter()
            .map(|w| [("CONDITION", w.condition.index() as f64)])
            .collect();
        let variants: Vec<&[(&str, f64)]> = constants.iter().map(|c| &c[..]).collect();
        let lens = Lens::new(
            gpu,
            "Porthole",
            SHADER,
            std::mem::size_of::<Params>() as u64,
            &variants,
            Some(BAKE),
        );
        Ok(Self {
            lens,
            seed: None,
            shift: 0.0,
            pending: 0,
            stop: 0,
            condition: Condition::CalmDawn,
            baked: None,
            clock: 0.0,
            course: 0.0,
            origin: [0.0; 2],
        })
    }

    /// The condition of stop `stop`: one that suits the hour at its middle,
    /// never the one before it. Each day's are worked out from its first
    /// stop on, which is only kept from the dice's choice for the stop
    /// before it; the last stop of the day keeps from the next day's first.
    fn condition_of(seed: u64, stop: i64) -> Condition {
        let stops = (DAY / HOLD) as i64;
        let first = stop.div_euclid(stops) * stops;
        let opening = |first: i64| {
            let before = Self::choose(seed, first - 1, &[]);
            Self::choose(seed, first, &[before])
        };
        let mut c = opening(first);
        for k in first + 1..=stop {
            c = if k == first + stops - 1 {
                Self::choose(seed, k, &[c, opening(first + stops)])
            } else {
                Self::choose(seed, k, &[c])
            };
        }
        c
    }

    /// The dice's choice of weather for stop `stop` of those that suit its
    /// hour, keeping from `not` where there are others.
    fn choose(seed: u64, stop: i64, not: &[Condition]) -> Condition {
        let f = ((stop as f64 + 0.5) * HOLD / DAY).rem_euclid(1.0) as f32;
        let part = part_of_day(f);
        let suits = WEATHERS.iter().filter(|w| w.when & part != 0);
        let fresh: Vec<Condition> = suits
            .clone()
            .map(|w| w.condition)
            .filter(|c| !not.contains(c))
            .collect();
        let pool = if fresh.is_empty() {
            suits.map(|w| w.condition).collect()
        } else {
            fresh
        };
        let mut dice = Dice::new(seed ^ (stop as u64).wrapping_mul(0x2545_f491_4f6c_dd1d));
        pool[((dice.next() * pool.len() as f32) as usize).min(pool.len() - 1)]
    }

    /// Draw `params` into `frame`, baking the clouds first if they are not
    /// yet for this stop or have drifted off the strip.
    fn draw(&mut self, gpu: &Graphics, params: &mut Params, frame: usize) -> Result<()> {
        let seed = self.seed.unwrap_or(0);
        // How far the clouds have drifted (`params` holds it in
        // `strip.x`), and how far they had when the strip was baked.
        let drift = params.strip[0];
        let baked = match self.baked {
            Some((s, stop, at)) if s == seed && stop == self.stop && (drift - at).abs() < DRIFT => {
                at
            }
            _ => {
                params.bake[0] = -drift;
                params.strip[0] = 0.0;
                self.lens.bake(gpu, bytemuck::bytes_of(params));
                self.baked = Some((seed, self.stop, drift));
                drift
            }
        };
        params.bake[0] = -baked;
        params.strip[0] = drift - baked;
        self.lens.render(
            gpu,
            bytemuck::bytes_of(params),
            frame,
            self.condition.index(),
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
            self.pending = 0;
            self.course = dice.range(0.0, 360.0);
            self.origin = [dice.range(-35.0, 35.0), dice.range(-170.0, 170.0)];
        }
        if self.pending != 0 {
            // A swipe: on to the start of the next stop, or back to the
            // start of this one or one before.
            let clock = seconds + self.shift;
            let stop = (clock / HOLD).floor() as i64 + self.pending as i64;
            let stop = if self.pending < 0 { stop + 1 } else { stop };
            self.shift = stop as f64 * HOLD - seconds;
            self.pending = 0;
        }
        let clock = seconds + self.shift;
        self.clock = clock;
        let stop = (clock / HOLD).floor() as i64;
        self.stop = stop;
        let condition = Self::condition_of(seed, stop);
        self.condition = condition;
        let weather = condition.weather();
        let f = (clock / DAY).rem_euclid(1.0) as f32;

        let (sun_bearing, sun_elevation) = sun_at(f);
        let (moon_bearing, moon_elevation) = moon_at(f);
        let sun = direction(sun_bearing, sun_elevation);
        let moon = direction(moon_bearing, moon_elevation);
        let light = Light::new(sun_elevation, moon_elevation, weather);
        // The clouds are lit by the sun, or by the moon once it is dark.
        let (lamp, lamp_strength) = if sun_elevation > -0.08 {
            (sun, 1.0 - weather.overcast)
        } else {
            (moon, 0.4 * (1.0 - weather.overcast))
        };

        // The ship's motion: a roll that lifts and drops the horizon, and a
        // little pitch that tilts it, each two swells beating.
        let t = clock as f32;
        let roll = weather.roll.to_radians();
        let w = std::f32::consts::TAU / weather.period;
        let lift = roll * (0.8 * (t * w).sin() + 0.2 * (t * w * 1.37 + 1.0).sin());
        let tilt = 0.25 * roll * (t * w * 0.71 + 2.0).sin();
        // The view looks a little up from level, so the sky has the most.
        let pitch = 0.1 + lift;

        // The clouds drift right with the wind.
        let drift_speed = 0.0008 + 0.00035 * weather.force as f64;
        let drift = ((clock * drift_speed).rem_euclid(std::f64::consts::TAU * 8.0)) as f32;
        let mut dice = Dice::new(seed ^ (stop as u64).wrapping_mul(0x9e37_79b9));
        let cloud_seed = [dice.range(0.0, 60.0), dice.range(0.0, 60.0)];
        let mut cover = weather.cover;
        if condition == Condition::TradeWinds {
            cover += dice.range(-0.08, 0.06);
        }

        let water = scale3(weather.water, 0.04 + 0.96 * light.day);
        let water = mix3(water, scale3(light.horizon, 0.08), 0.3);
        let haze = 3.0 / weather.visibility;

        // The waves: the swell's tile carried past by the ship's way and
        // running in towards it, the chop's at an angle across it.
        let [swell, chop, long, short] = weather.waves;
        let travel = |length: f32, angle: f32| -> [f32; 2] {
            // Twelve knots, and deep-water waves' own speed.
            let way = 6.0 * clock;
            let speed = (9.81 * length as f64 / std::f64::consts::TAU).sqrt() * clock;
            let (s, c) = (angle as f64).sin_cos();
            let x = way + speed * 0.3;
            let z = -speed;
            [
                ((c * x + s * z) / length as f64).rem_euclid(1.0) as f32,
                ((-s * x + c * z) / length as f64).rem_euclid(1.0) as f32,
            ]
        };
        let [bx, bz] = travel(long, 0.0);
        let [cx, cz] = travel(short, 0.9);
        let (glint, glint_light) = if sun_elevation > -0.03 {
            (light.sun, 0.05)
        } else {
            (light.moon, 0.6 * smooth(-0.05, 0.2, moon_elevation.sin()))
        };
        let clear = 1.0 - weather.overcast;
        let glint = scale3(glint, glint_light * clear * clear);
        let foam = scale3(mix3(light.horizon, light.cloud_lit, 0.5), 0.9);
        Params {
            frame: [SIZE as f32 * 0.5, SIZE as f32 * 0.5, FIELD, 1.0 / FIELD],
            view: [tilt, pitch, LENS, EYE],
            sun: [sun[0], sun[1], sun[2], 0.0095],
            sun_light: [
                light.sun[0] * (1.0 - weather.overcast),
                light.sun[1] * (1.0 - weather.overcast),
                light.sun[2] * (1.0 - weather.overcast),
                1.6,
            ],
            moon: [moon[0], moon[1], moon[2], 0.0085],
            moon_light: [
                light.moon[0] * (1.0 - weather.overcast),
                light.moon[1] * (1.0 - weather.overcast),
                light.moon[2] * (1.0 - weather.overcast),
                0.03,
            ],
            zenith: [
                light.zenith[0],
                light.zenith[1],
                light.zenith[2],
                light.stars * (1.0 - weather.overcast),
            ],
            horizon: [light.horizon[0], light.horizon[1], light.horizon[2], haze],
            glow: [light.glow[0], light.glow[1], light.glow[2], 0.0],
            water: [water[0], water[1], water[2], 0.0],
            cloud_shade: [
                light.cloud_shade[0],
                light.cloud_shade[1],
                light.cloud_shade[2],
                0.0,
            ],
            cloud_lit: [
                light.cloud_lit[0],
                light.cloud_lit[1],
                light.cloud_lit[2],
                0.0,
            ],
            light: [lamp[0], lamp[1], lamp[2], lamp_strength],
            strip: [drift, 1.0 / STRIP, 1.0 / STRIP_TOP, 0.0],
            bake: [drift, cover, weather.cloud_scale, weather.cloud_kind],
            bake_seed: [cloud_seed[0], cloud_seed[1], 0.0, 0.0],
            // The tile's slopes are an eighth of its height's over its side,
            // and it holds three crests: a wave's length is a third of it.
            waves: [
                8.0 / 3.0 * swell / long,
                8.0 / 3.0 * chop / short,
                long * 3.0,
                short * 3.0,
            ],
            wave_shift: [bx, bz, cx, cz],
            glint: [glint[0], glint[1], glint[2], weather.smooth],
            foam: [foam[0], foam[1], foam[2], weather.breaking],
        }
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
        let stop = (0..(DAY / HOLD) as i64 * 8)
            .find(|&k| Self::condition_of(seed, k).weather().name == name)
            .expect("a stop with the condition");
        let seconds = scene.seconds_for(stop as f64 * HOLD + 40.0, seed);
        scene.frame_at(&gpu, seconds, seed)
    }

    /// The voyage's position: where it set out, moved along its course.
    fn position(&self) -> String {
        // Twelve knots, a minute of latitude a nautical mile; the voyage's
        // clock runs 48 times the day's, so the ship covers ground at that.
        let hours = self.clock / DAY * 24.0;
        let miles = 12.0 * hours as f32;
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
        let mut params = self.params(seconds, seed);
        self.draw(gpu, &mut params, frame)
    }

    fn texture(&self, frame: usize) -> wgpu::Texture {
        self.lens.texture(frame)
    }

    fn travel(&mut self, legs: i32) {
        self.pending += legs;
    }

    fn whereabouts(&self) -> Option<String> {
        Some(self.condition.weather().name.to_string())
    }

    /// Every condition in turn, at an hour that suits it, a quarter of a
    /// minute into its stop.
    fn diagnose(&mut self, step: usize) -> Option<(String, Option<f64>)> {
        let seed = self.seed?;
        let weather = WEATHERS.get(step)?;
        let stops = (DAY / HOLD) as i64;
        let stop = (0..stops * 8)
            .find(|&k| Self::condition_of(seed, k) == weather.condition)
            .unwrap_or(0);
        let clock = 10_000.0 + step as f64 * 1_000.0;
        self.shift = stop as f64 * HOLD + 15.0 - clock;
        self.pending = 0;
        Some((weather.name.to_string(), Some(clock)))
    }

    fn hud(&self) -> Option<Hud> {
        let weather = self.condition.weather();
        let f = (self.clock / DAY).rem_euclid(1.0) as f32;
        let lines = vec![
            (weather.name.to_string(), weather.what.to_string()),
            ("Ship's time".into(), ship_time(f)),
            ("Position".into(), self.position()),
            (
                "Course".into(),
                format!("{:03}° · 12 kn", self.course as u32),
            ),
            (
                "Wind".into(),
                format!("Force {} · {}", weather.force, weather.wind),
            ),
            ("Sea".into(), weather.sea.into()),
            ("Barometer".into(), format!("{:.0} hPa", weather.pressure)),
        ];
        Some(Hud {
            title: "AT SEA".into(),
            lines,
            ..Hud::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_of_the_day_has_weather() {
        for part in [DAWN, MORNING, MIDDAY, AFTERNOON, DUSK, NIGHT] {
            let suits = WEATHERS.iter().filter(|w| w.when & part != 0).count();
            assert!(suits >= 2, "part {part}: {suits} conditions");
        }
        for (i, w) in WEATHERS.iter().enumerate() {
            assert_eq!(w.condition.index(), i);
        }
    }

    #[test]
    fn the_weather_suits_the_hour_and_changes() {
        for seed in 0..4 {
            let mut last = None;
            for stop in 0..(DAY / HOLD) as i64 * 3 {
                let c = Porthole::condition_of(seed, stop);
                let f = ((stop as f64 + 0.5) * HOLD / DAY).rem_euclid(1.0) as f32;
                assert!(c.weather().when & part_of_day(f) != 0, "{c:?} at {f}");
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
        // Continuous through sunrise and sunset.
        for f in [SUNRISE, SUNSET] {
            let a = direction(sun_at(f - 1e-4).0, sun_at(f - 1e-4).1);
            let b = direction(sun_at(f + 1e-4).0, sun_at(f + 1e-4).1);
            assert!((0..3).all(|i| (a[i] - b[i]).abs() < 0.01), "{f}");
        }
        assert_eq!(ship_time(SUNRISE), "06:00");
        assert_eq!(ship_time(SUNSET), "20:00");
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
        // Through a day, every hundredth of it.
        for k in 0..20 {
            let seconds = scene.seconds_for(k as f64 * DAY / 20.0 + 30.0, seed);
            let pixels = scene.frame_at(&gpu, seconds, seed);
            save(format!("day-{k:02}"), pixels);
        }
    }
}
