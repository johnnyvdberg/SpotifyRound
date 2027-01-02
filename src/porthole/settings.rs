//! What the porthole's settings page sets: how much its heads-up display
//! says, what time of day it is out there, and how often each thing shows.
//! Kept in `porthole.toml`, next to the app's own configuration.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::scene::{Cast, Land, Pace};
use super::sights::Sight;
use super::{
    Condition, DAY, HOLD, SEASONS, SUNRISE, SUNSET, Season, middle_of, part_of_day, ship_time,
};

/// The settings' file, in the configuration directory.
const FILE: &str = "porthole.toml";

/// How much the heads-up display says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Detail {
    /// No pill at all.
    Off,
    /// The weather, the time and the sights.
    Short,
    #[default]
    Full,
}

/// What time of day it is out there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Time {
    /// The voyage's own day, half an hour long.
    #[default]
    Auto,
    /// The clock on the wall.
    System,
    Dawn,
    Noon,
    Evening,
    Night,
}

/// What season it is out there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Year {
    /// The voyage's own: a day of each, one after another.
    #[default]
    Auto,
    /// The calendar's.
    System,
    Spring,
    Summer,
    Autumn,
    Winter,
}

/// What the stops' hours and weather go by.
pub(super) type HoursBy = (Time, Year, Option<Condition>);

/// How often something shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Often {
    Off,
    Rare,
    #[default]
    Normal,
    #[serde(rename = "often")]
    Frequent,
}

impl Often {
    /// How many times as often as it comes by itself.
    pub fn times(self) -> f32 {
        match self {
            Often::Off => 0.0,
            Often::Rare => 0.3,
            Often::Normal => 1.0,
            Often::Frequent => 3.0,
        }
    }

    /// What it makes of a chance.
    pub fn chance(self, usual: f32) -> f32 {
        (usual * self.times()).min(1.0)
    }

    /// What it makes of the time between two of something: endless when off.
    pub fn apart(self) -> f32 {
        match self {
            Often::Off => f32::INFINITY,
            Often::Rare => 3.0,
            Often::Normal => 1.0,
            Often::Frequent => 0.5,
        }
    }
}

/// What besides the sights comes as often as it is set to.
const COASTS: &str = "coasts";
const SEAS: &str = "seas";
const STRIKES: &str = "strikes";
const OTHERS: [(&str, &str, &str); 3] = [
    (COASTS, "Coastlines", "Cliffs, ports, islands far off"),
    (SEAS, "Seas over the glass", "In gales and hurricanes"),
    (
        STRIKES,
        "Storm lightning",
        "Thunder, lightning storms, gales",
    ),
];

/// Each sight's name in the file and on the page, and when it comes.
const SIGHTS: [(Sight, &str, &str, &str); 40] = [
    (Sight::Gulls, "gulls", "Gulls", "By day"),
    (
        Sight::Albatross,
        "albatross",
        "Albatross",
        "By day, in wind",
    ),
    (Sight::Gannets, "gannets", "Gannets", "By day"),
    (Sight::Puffins, "puffins", "Puffins", "By day, in the cold"),
    (
        Sight::StormPetrels,
        "storm-petrels",
        "Storm petrels",
        "In rough weather",
    ),
    (Sight::Dolphins, "dolphins", "Dolphins", "By day"),
    (
        Sight::FlyingFish,
        "flying-fish",
        "Flying fish",
        "By day, in the warm",
    ),
    (Sight::Whale, "whale", "Whale", "By day"),
    (
        Sight::Breach,
        "breach",
        "Whale breaching",
        "By day, in fair weather",
    ),
    (Sight::Orcas, "orcas", "Orcas", "By day"),
    (Sight::Turtle, "turtle", "Turtle", "By day, in the warm"),
    (
        Sight::SharkFin,
        "shark",
        "Shark's fin",
        "By day, in the warm",
    ),
    (Sight::Ship, "ship", "Passing ships", "Day and night"),
    (
        Sight::FishingFleet,
        "fishing-fleet",
        "Fishing fleet",
        "By night",
    ),
    (Sight::Airship, "airship", "Airship", "In fair weather"),
    (
        Sight::Bottle,
        "bottle",
        "Message in a bottle",
        "By day, in the warm",
    ),
    (
        Sight::Lighthouse,
        "lighthouse",
        "Lighthouse",
        "Storms and moonlight",
    ),
    (
        Sight::Floe,
        "floe",
        "Seals and penguins",
        "By day, in the cold",
    ),
    (Sight::IceTower, "ice-tower", "Great iceberg", "In the cold"),
    (
        Sight::Calving,
        "calving",
        "Iceberg calving",
        "In the high latitudes",
    ),
    (
        Sight::Sunbeams,
        "sunbeams",
        "Sunbeams",
        "By day, under cloud",
    ),
    (Sight::Rainbow, "rainbow", "Rainbow", "By day, in showers"),
    (
        Sight::SunDogs,
        "sun-dogs",
        "Sun dogs",
        "A low sun in the cold",
    ),
    (
        Sight::GreenFlash,
        "green-flash",
        "Green flash",
        "Sunrise and sunset",
    ),
    (Sight::Eclipse, "eclipse", "Eclipse", "By day"),
    (Sight::Waterspout, "waterspout", "Waterspout", "In a squall"),
    (
        Sight::Lightning,
        "lightning",
        "Distant lightning",
        "By night",
    ),
    (
        Sight::ShootingStars,
        "shooting-stars",
        "Shooting stars",
        "On clear nights",
    ),
    (
        Sight::MeteorShower,
        "meteor-shower",
        "Meteor shower",
        "On clear nights",
    ),
    (Sight::Fireball, "fireball", "Fireball", "On clear nights"),
    (Sight::Comet, "comet", "Great comet", "On clear nights"),
    (
        Sight::Satellite,
        "satellite",
        "Satellite",
        "On clear nights",
    ),
    (
        Sight::AuroraSurge,
        "aurora",
        "Aurora flaring",
        "High latitudes, by night",
    ),
    (
        Sight::GlowingWake,
        "glowing-wake",
        "Glowing wake",
        "By moonlight",
    ),
    (Sight::Fireworks, "fireworks", "Fireworks", "By night"),
    (Sight::Lanterns, "lanterns", "Sky lanterns", "By night"),
    (Sight::Rocket, "rocket", "Rocket launch", "In fair weather"),
    (Sight::Volcano, "volcano", "Volcano", "In fair weather"),
    (
        Sight::GhostShip,
        "ghost-ship",
        "The Flying Dutchman",
        "In fog, by night",
    ),
    (Sight::Kraken, "kraken", "The kraken", "In storms, seldom"),
];

/// How often each thing shows, by its name in [`SIGHTS`] and [`OTHERS`]:
/// only those not left as they come; and what a scene makes of them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Showings {
    set: BTreeMap<String, Often>,
    #[serde(skip)]
    pub cast: Cast,
}

impl Showings {
    fn of(&self, name: &str) -> Often {
        self.set.get(name).copied().unwrap_or_default()
    }

    pub fn sight(&self, sight: Sight) -> Often {
        if !self.cast.has(sight) {
            return Often::Off;
        }
        let row = SIGHTS.iter().find(|s| s.0 == sight);
        row.map_or(Often::Normal, |s| self.of(s.1))
    }

    pub fn coasts(&self) -> Often {
        self.cast.pace.step(self.of(COASTS))
    }

    /// What is to lie on the horizon.
    pub fn land(&self) -> Land {
        self.cast.land
    }

    /// How much is to happen.
    pub fn pace(&self) -> Pace {
        self.cast.pace
    }

    pub fn seas(&self) -> Often {
        self.cast.pace.step(self.of(SEAS))
    }

    pub fn strikes(&self) -> Often {
        self.cast.pace.step(self.of(STRIKES))
    }

    fn set(&mut self, name: &str, often: Often) {
        if often == Often::Normal {
            self.set.remove(name);
        } else {
            self.set.insert(name.to_string(), often);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub details: Detail,
    pub time: Time,
    pub season: Year,
    pub showings: Showings,
    /// The one weather of the scene shown, and which showing of a scene it
    /// is: another begins at a new stop. Not saved.
    #[serde(skip)]
    pub(super) weather: Option<Condition>,
    #[serde(skip)]
    pub(super) take: u32,
}

/// A row of the settings page: what it sets, a word on it, what it can be
/// set to and which of them it is. A heading has nothing to be set to.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: &'static str,
    pub hint: &'static str,
    pub options: Vec<&'static str>,
    pub choice: usize,
}

const DETAILS: [Detail; 3] = [Detail::Off, Detail::Short, Detail::Full];
const TIMES: [Time; 6] = [
    Time::Auto,
    Time::System,
    Time::Dawn,
    Time::Noon,
    Time::Evening,
    Time::Night,
];
const YEARS: [Year; 6] = [
    Year::Auto,
    Year::System,
    Year::Spring,
    Year::Summer,
    Year::Autumn,
    Year::Winter,
];
const OFTEN: [Often; 4] = [Often::Off, Often::Rare, Often::Normal, Often::Frequent];

/// What a row of the page sets.
enum Sets {
    Nothing,
    Details,
    Time,
    Year,
    Showing(&'static str),
}

/// The page's rows, from the top.
fn page() -> impl Iterator<Item = (Sets, &'static str, &'static str)> {
    let top = [
        (Sets::Details, "Details pill", "At the top of the glass"),
        (Sets::Time, "Time of day", "Auto runs a day in half an hour"),
        (Sets::Year, "Season", "Auto has a day of each"),
        (Sets::Nothing, "HOW OFTEN", ""),
    ];
    let others = OTHERS.map(|(name, label, hint)| (Sets::Showing(name), label, hint));
    let sights = SIGHTS.map(|(_, name, label, hint)| (Sets::Showing(name), label, hint));
    top.into_iter().chain(others).chain(sights)
}

fn place<T: PartialEq>(all: &[T], it: &T) -> usize {
    all.iter().position(|one| one == it).unwrap_or(0)
}

impl Settings {
    /// The hours the stops have by them, and what those go by.
    pub(super) fn hours(&self) -> Hours {
        Hours::new(self.time)
            .in_year(self.season)
            .under(self.weather)
    }

    pub(super) fn hours_by(&self) -> HoursBy {
        (self.time, self.season, self.weather)
    }

    /// Those saved in `dir`; as they come where there are none, or none that
    /// can be read.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) => {
                if err.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!(%err, path = %path.display(), "reading the porthole's settings");
                }
                return Self::default();
            }
        };
        toml::from_str(&text).unwrap_or_else(|err| {
            tracing::warn!(%err, path = %path.display(), "the porthole's settings make no sense");
            Self::default()
        })
    }

    pub fn save(&self, dir: &Path) -> anyhow::Result<()> {
        let text = toml::to_string(self)?;
        crate::config::write_private(&dir.join(FILE), text.as_bytes())
    }

    pub fn rows(&self) -> Vec<Row> {
        page()
            .map(|(sets, label, hint)| {
                let (options, choice): (&'static [&'static str], usize) = match sets {
                    Sets::Nothing => (&[], 0),
                    Sets::Details => (&["Off", "Short", "Full"], place(&DETAILS, &self.details)),
                    Sets::Time => (
                        &["Auto", "System", "Dawn", "Noon", "Evening", "Night"],
                        place(&TIMES, &self.time),
                    ),
                    Sets::Year => (
                        &["Auto", "System", "Spring", "Summer", "Autumn", "Winter"],
                        place(&YEARS, &self.season),
                    ),
                    Sets::Showing(name) => (
                        &["Off", "Rare", "Normal", "Often"],
                        place(&OFTEN, &self.showings.of(name)),
                    ),
                };
                Row {
                    label,
                    hint,
                    options: options.to_vec(),
                    choice,
                }
            })
            .collect()
    }

    /// Set the page's row `row` to its option `choice`.
    pub fn choose(&mut self, row: usize, choice: usize) {
        match page().nth(row) {
            Some((Sets::Details, ..)) => {
                self.details = DETAILS.get(choice).copied().unwrap_or(self.details);
            }
            Some((Sets::Time, ..)) => self.time = TIMES.get(choice).copied().unwrap_or(self.time),
            Some((Sets::Year, ..)) => {
                self.season = YEARS.get(choice).copied().unwrap_or(self.season);
            }
            Some((Sets::Showing(name), ..)) => {
                if let Some(&often) = OFTEN.get(choice) {
                    self.showings.set(name, often);
                }
            }
            Some((Sets::Nothing, ..)) | None => {}
        }
    }
}

/// Which stretch of the day each stop has. On the voyage's own time the day's
/// stops one after another; else the same one over and over, its hundred
/// seconds played again behind each change of stop. Under one weather for all
/// of them, only those it comes in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hours {
    time: Time,
    /// The stretch until stop `from`, and from it on.
    was: i64,
    now: i64,
    from: i64,
    weather: Option<Condition>,
    year: Year,
    /// The calendar's season until stop `next_from`, and from it on.
    seasons: [Season; 2],
    next_from: i64,
}

impl Default for Hours {
    fn default() -> Self {
        Self::new(Time::Auto)
    }
}

impl Hours {
    pub fn new(time: Time) -> Self {
        let now = match time {
            Time::Auto => 0,
            Time::System => stretch(local_time()),
            // The sun just up; at its highest; going down; the moon high.
            Time::Dawn => 1,
            Time::Noon => 7,
            Time::Evening => 13,
            Time::Night => 16,
        };
        Self {
            time,
            was: now,
            now,
            from: i64::MIN,
            weather: None,
            year: Year::Auto,
            seasons: [Season::Spring; 2],
            next_from: i64::MIN,
        }
    }

    /// Those hours in the seasons `year`.
    pub(super) fn in_year(self, year: Year) -> Self {
        let seasons = if year == Year::System {
            [season_on(local_time().day); 2]
        } else {
            self.seasons
        };
        Self {
            year,
            seasons,
            ..self
        }
    }

    /// Whether the seasons turn, each day of the voyage another.
    pub(super) fn turns(self) -> bool {
        self.year == Year::Auto
    }

    /// The season at stop `stop` of the visit `seed`: on the voyage's own, each
    /// of its days the next, the first whichever the visit has. One weather for
    /// all the stops has a season it comes in.
    pub(super) fn season(self, seed: u64, stop: i64) -> Season {
        let season = match self.year {
            Year::Auto => {
                let day = stop.div_euclid((DAY / HOLD) as i64);
                let first = (seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 62) as i64;
                SEASONS[(day + first).rem_euclid(4) as usize]
            }
            Year::System => self.seasons[usize::from(stop >= self.next_from)],
            Year::Spring => Season::Spring,
            Year::Summer => Season::Summer,
            Year::Autumn => Season::Autumn,
            Year::Winter => Season::Winter,
        };
        let has = |s: &Season| self.weather.is_none_or(|w| w.seasons() & s.bit() != 0);
        if has(&season) {
            return season;
        }
        SEASONS.into_iter().find(has).unwrap_or(season)
    }

    /// Those hours with `weather` at every stop, if there is one.
    pub(super) fn under(self, weather: Option<Condition>) -> Self {
        Self { weather, ..self }
    }

    pub(super) fn weather(self) -> Option<Condition> {
        self.weather
    }

    /// Whether the stops have other hours than the voyage's own.
    pub fn stands(self) -> bool {
        self.time != Time::Auto || self.weather.is_some()
    }

    /// Keep up with the clock on the wall, at stop `stop`: from the stop
    /// after next, as what comes next has been announced.
    pub fn follow(&mut self, stop: i64) {
        if self.year == Year::System && stop >= self.next_from {
            let now = season_on(local_time().day);
            if now != self.seasons[1] {
                (self.seasons, self.next_from) = ([self.seasons[1], now], stop + 2);
            }
        }
        if self.time == Time::System && stop >= self.from {
            let now = stretch(local_time());
            if now != self.now {
                (self.was, self.now, self.from) = (self.now, now, stop + 2);
            }
        }
    }

    /// The stop of the voyage's own day whose hour stop `stop` has.
    pub fn of(self, stop: i64) -> i64 {
        let set = match self.time {
            Time::Auto => stop,
            _ if stop < self.from => self.was,
            _ => self.now,
        };
        let Some(weather) = self.weather else {
            return set;
        };
        let stops = (DAY / HOLD) as i64;
        let when = weather.weather().when;
        let mut suits = (0..stops).filter(|&k| when & part_of_day(middle_of(k)) != 0);
        if self.time == Time::Auto {
            // Those one after another.
            let n = suits.clone().count() as i64;
            return suits.nth(set.rem_euclid(n.max(1)) as usize).unwrap_or(set);
        }
        // The nearest to the hour set, before it or after.
        let off = |k: i64| {
            let on = (k - set).rem_euclid(stops);
            on.min(stops - on)
        };
        suits.min_by_key(|&k| off(k)).unwrap_or(set)
    }

    /// How far through the day the voyage's `clock` is, 0 to 1.
    pub fn through(self, clock: f64) -> f32 {
        let stop = (clock / HOLD).floor() as i64;
        let into = clock - stop as f64 * HOLD;
        ((self.of(stop) as f64 * HOLD + into) / DAY).rem_euclid(1.0) as f32
    }

    /// Where in the days the sky is `into` seconds into stop `stop`, or before
    /// it or after. Where every stop has the same stretch of the day it goes on
    /// through one and back through the next, so the sun and the moon never
    /// leap.
    pub fn sky(self, stop: i64, into: f64) -> f64 {
        let on = if self.time == Time::Auto || stop.rem_euclid(2) == 0 {
            into
        } else {
            HOLD - into
        };
        (self.of(stop) as f64 * HOLD + on) / DAY
    }

    /// The time in words, `f` through the day.
    pub fn words(self, f: f32) -> String {
        if self.time != Time::System {
            return ship_time(f);
        }
        let now = local_time();
        format!("{:02}:{:02}", now.minutes / 60, now.minutes % 60)
    }
}

/// The clock on the wall: minutes since midnight, the day of the year, and
/// how many of the minutes are summer time's.
#[derive(Clone, Copy, Debug)]
struct Wall {
    minutes: i32,
    day: i32,
    summer: i32,
}

fn local_time() -> Wall {
    let since = crate::diagnostics::unix_now() as i64;
    #[cfg(target_os = "linux")]
    {
        let mut at = std::mem::MaybeUninit::<libc::tm>::uninit();
        let seconds: libc::time_t = since;
        // SAFETY: `localtime_r` fills `at` in from `seconds`, both ours, and
        // says by a null pointer if it did not.
        let at = unsafe {
            if libc::localtime_r(&seconds, at.as_mut_ptr()).is_null() {
                None
            } else {
                Some(at.assume_init())
            }
        };
        if let Some(at) = at {
            return Wall {
                minutes: at.tm_hour * 60 + at.tm_min,
                day: at.tm_yday,
                summer: if at.tm_isdst > 0 { 60 } else { 0 },
            };
        }
    }
    Wall {
        minutes: (since / 60 % 1440) as i32,
        day: (since / 86_400 % 365) as i32,
        summer: 0,
    }
}

/// The season on day `day` of the year (0 the first of January), as the
/// weather has it in the north: whole months, winter from December on.
fn season_on(day: i32) -> Season {
    match day {
        59..=150 => Season::Spring,
        151..=242 => Season::Summer,
        243..=333 => Season::Autumn,
        _ => Season::Winter,
    }
}

/// The stretch of the voyage's day that goes with `wall`: its sunrise and
/// sunset put where they are at that time of the year in the middle of
/// Europe.
fn stretch(wall: Wall) -> i64 {
    // How near midsummer it is: 1 then, -1 at midwinter.
    let season = -((wall.day as f32 + 10.0) / 365.25 * std::f32::consts::TAU).cos();
    let up = (6.5 - 2.2 * season) * 60.0 + wall.summer as f32;
    let down = (18.7 + 2.2 * season) * 60.0 + wall.summer as f32;
    let now = wall.minutes as f32;
    let f = if (up..down).contains(&now) {
        SUNRISE + (SUNSET - SUNRISE) * (now - up) / (down - up)
    } else {
        let night = 1440.0 - (down - up);
        SUNSET + (1.0 - SUNSET + SUNRISE) * (now - down).rem_euclid(1440.0) / night
    };
    let stops = (DAY / HOLD) as i64;
    ((f.rem_euclid(1.0) as f64 * DAY / HOLD) as i64).min(stops - 1)
}

#[cfg(test)]
mod tests {
    use super::super::{DUSK, MIDDAY, NIGHT, sun_at};
    use super::*;

    #[test]
    fn what_is_chosen_is_kept() {
        let dir = std::env::temp_dir().join(format!("porthole-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(Settings::load(&dir), Settings::default());
        let mut settings = Settings::default();
        let rows = settings.rows();
        for (i, row) in rows.iter().enumerate() {
            if !row.options.is_empty() {
                settings.choose(i, i % row.options.len());
            }
        }
        settings.save(&dir).unwrap();
        let again = Settings::load(&dir);
        assert_eq!(again, settings);
        for (i, row) in again.rows().iter().enumerate() {
            if !row.options.is_empty() {
                assert_eq!(row.choice, i % row.options.len(), "{}", row.label);
            }
        }
        std::fs::write(dir.join(FILE), "time = \"teatime\"").unwrap();
        assert_eq!(Settings::load(&dir), Settings::default());
        std::fs::write(dir.join(FILE), "time = \"noon\"").unwrap();
        assert_eq!(Settings::load(&dir).time, Time::Noon);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_sight_has_its_row() {
        for (i, a) in SIGHTS.iter().enumerate() {
            assert!(SIGHTS[i + 1..].iter().all(|b| a.0 != b.0 && a.1 != b.1));
        }
        for sight in super::super::sights::every() {
            assert!(SIGHTS.iter().any(|s| s.0 == sight), "{sight:?}");
        }
    }

    #[test]
    fn a_set_hour_stands() {
        for (time, part) in [
            (Time::Noon, MIDDAY),
            (Time::Evening, DUSK),
            (Time::Night, NIGHT),
        ] {
            let hours = Hours::new(time);
            for stop in [0, 5, 400] {
                assert_eq!(part_of_day(middle_of(hours.of(stop))), part);
                let f = hours.through((stop as f64 + 0.5) * HOLD);
                assert!((f - middle_of(hours.of(stop))).abs() < 1e-4);
            }
        }
        let dawn = Hours::new(Time::Dawn);
        assert!(sun_at(dawn.through(10.0)).1 > 0.0);
        let own = Hours::new(Time::Auto);
        assert_eq!(own.of(12), 12);
        assert!((own.through(DAY * 3.25) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn the_calendar_has_its_seasons() {
        for (day, season) in [
            (1, Season::Winter),
            (100, Season::Spring),
            (200, Season::Summer),
            (290, Season::Autumn),
            (350, Season::Winter),
        ] {
            assert_eq!(season_on(day), season, "day {day}");
        }
        let hours = Hours::new(Time::Auto).in_year(Year::System);
        assert_eq!(hours.season(1, 0), hours.season(9, 500));
    }

    #[test]
    fn the_wall_clock_keeps_the_seasons() {
        let sun = |minutes: i32, day: i32, summer: i32| {
            let stop = stretch(Wall {
                minutes,
                day,
                summer,
            });
            sun_at(middle_of(stop)).1
        };
        // Noon and midnight, whatever the season.
        for (day, summer) in [(0, 0), (172, 60), (355, 0)] {
            assert!(sun(12 * 60 + 40, day, summer) > 0.8);
            assert!(sun(30, day, summer) < -0.1);
        }
        // Nine in the evening: light in June, dark in December.
        assert!(sun(21 * 60, 172, 60) > 0.0);
        assert!(sun(21 * 60, 355, 0) < -0.1);
        assert!(sun(18 * 60 + 30, 355, 0) < 0.0);
    }
}
