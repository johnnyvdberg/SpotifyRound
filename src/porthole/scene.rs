//! The scene creator: a time of day, a weather, a coast and what happens
//! there, picked by hand and laid over the saved settings, which stay as they
//! are and come back when the scene is over.

use super::settings::{Hours, Often, Row, Settings, Time};
use super::sights::{self, Coast, Sight};
use super::{Condition, WEATHERS, middle_of, part_of_day};

/// What lies along the horizon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Land {
    /// Now and then a coast, as often as set.
    #[default]
    Saved,
    Open,
    Coast(Coast),
}

/// Which of the sights may show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Events {
    None,
    /// The everyday ones: birds, beasts, ships, a lighthouse, plays of light.
    Mild,
    #[default]
    All,
}

/// How much happens, against what the settings make of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pace {
    Fewer,
    #[default]
    Saved,
    More,
    Many,
}

impl Pace {
    /// How many times as many sights.
    pub fn times(self) -> f32 {
        match self {
            Pace::Fewer => 0.4,
            Pace::Saved => 1.0,
            Pace::More => 1.75,
            Pace::Many => 3.0,
        }
    }

    /// What it makes of how often something else is set to come: a step more
    /// or less, but what is off stays off.
    pub fn step(self, often: Often) -> Often {
        match (self, often) {
            (Pace::Saved, _) | (_, Often::Off) => often,
            (Pace::Fewer, Often::Frequent) => Often::Normal,
            (Pace::Fewer, _) => Often::Rare,
            (_, Often::Rare) => Often::Normal,
            _ => Often::Frequent,
        }
    }
}

/// What a scene makes of what shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cast {
    pub land: Land,
    pub events: Events,
    pub pace: Pace,
}

impl Cast {
    /// Whether `sight` may show in it. A coast picked has the horizon to
    /// itself.
    pub fn has(self, sight: Sight) -> bool {
        let wanted = match self.events {
            Events::None => false,
            Events::Mild => !spectacular(sight),
            Events::All => true,
        };
        wanted && !(matches!(self.land, Land::Coast(_)) && sights::on_the_horizon(sight))
    }
}

/// Whether `sight` is more than an everyday one.
fn spectacular(sight: Sight) -> bool {
    matches!(
        sight,
        Sight::Lightning
            | Sight::Breach
            | Sight::Waterspout
            | Sight::AuroraSurge
            | Sight::Calving
            | Sight::MeteorShower
            | Sight::Eclipse
            | Sight::Comet
            | Sight::Volcano
            | Sight::IceTower
            | Sight::GhostShip
            | Sight::Fireworks
            | Sight::Rocket
            | Sight::Kraken
            | Sight::Fireball
    )
}

/// A scene as picked: whatever is `None` is as the settings have it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scene {
    time: Option<Time>,
    weather: Option<Condition>,
    cast: Cast,
}

const TIMES: [Option<Time>; 5] = [
    None,
    Some(Time::Dawn),
    Some(Time::Noon),
    Some(Time::Evening),
    Some(Time::Night),
];
const LANDS: [Land; 19] = [
    Land::Saved,
    Land::Open,
    Land::Coast(Coast::Cliffs),
    Land::Coast(Coast::Port),
    Land::Coast(Coast::Mountains),
    Land::Coast(Coast::Islands),
    Land::Coast(Coast::Lowland),
    Land::Coast(Coast::Fjord),
    Land::Coast(Coast::Glacier),
    Land::Coast(Coast::Stacks),
    Land::Coast(Coast::Palms),
    Land::Coast(Coast::Desert),
    Land::Coast(Coast::Village),
    Land::Coast(Coast::Turbines),
    Land::Coast(Coast::Castle),
    Land::Coast(Coast::Peaks),
    Land::Coast(Coast::Volcanic),
    Land::Coast(Coast::Karst),
    Land::Coast(Coast::Mesas),
];
const EVENTS: [Events; 3] = [Events::None, Events::Mild, Events::All];
const PACES: [Pace; 4] = [Pace::Fewer, Pace::Saved, Pace::More, Pace::Many];

/// Whether `weather` comes at `time`.
fn suits(time: Option<Time>, weather: Option<Condition>) -> bool {
    let (Some(time), Some(weather)) = (time, weather) else {
        return true;
    };
    weather.weather().when & part_of_day(middle_of(Hours::new(time).of(0))) != 0
}

impl Scene {
    /// The page's rows, from the top.
    pub fn rows(&self) -> Vec<Row> {
        let row = |label, hint, options: &[&'static str], choice: Option<usize>| Row {
            label,
            hint,
            options: options.to_vec(),
            choice: choice.unwrap_or(0),
        };
        let weathers: Vec<&'static str> = std::iter::once("Any")
            .chain(WEATHERS.iter().map(|w| w.name))
            .collect();
        let weather = self.weather.map_or(0, |w| w.index() + 1);
        vec![
            row(
                "Time",
                "Moves along if the weather needs it",
                &["As saved", "Dawn", "Noon", "Evening", "Night"],
                TIMES.iter().position(|&t| t == self.time),
            ),
            row(
                "Weather",
                "Any: changes as it goes",
                &weathers,
                Some(weather),
            ),
            row(
                "Landscape",
                "What lies on the horizon",
                &[
                    "As saved",
                    "Open sea",
                    "White cliffs",
                    "Port city",
                    "Mountains",
                    "Islands",
                    "Low coast",
                    "Fjord",
                    "Glacier",
                    "Sea stacks",
                    "Palm beach",
                    "Desert",
                    "Hill village",
                    "Wind farm",
                    "Castle",
                    "Snow peaks",
                    "Volcanic island",
                    "Limestone towers",
                    "Red mesas",
                ],
                LANDS.iter().position(|&l| l == self.cast.land),
            ),
            row(
                "Events",
                "Mild: birds, ships, lighthouses",
                &["None", "Mild", "All"],
                EVENTS.iter().position(|&e| e == self.cast.events),
            ),
            row(
                "How often",
                "Against your saved settings",
                &["Fewer", "Saved", "More", "Many"],
                PACES.iter().position(|&p| p == self.cast.pace),
            ),
        ]
    }

    /// Set the page's row `row` to its option `choice`. A weather that does
    /// not come at the time picked moves the time to one it does come at; a
    /// time the weather does not come at leaves the weather open.
    pub fn choose(&mut self, row: usize, choice: usize) {
        match row {
            0 => {
                self.time = TIMES.get(choice).copied().unwrap_or(self.time);
                if !suits(self.time, self.weather) {
                    self.weather = None;
                }
            }
            1 => {
                self.weather = choice
                    .checked_sub(1)
                    .and_then(|k| WEATHERS.get(k))
                    .map(|w| w.condition);
                if !suits(self.time, self.weather) {
                    let fits = TIMES[1..].iter().find(|&&t| suits(t, self.weather));
                    self.time = fits.copied().flatten();
                }
            }
            2 => self.cast.land = LANDS.get(choice).copied().unwrap_or(self.cast.land),
            3 => self.cast.events = EVENTS.get(choice).copied().unwrap_or(self.cast.events),
            4 => self.cast.pace = PACES.get(choice).copied().unwrap_or(self.cast.pace),
            _ => {}
        }
    }
}

/// What the porthole's pages set: the settings, which are saved, and the
/// scene, which is not.
#[derive(Clone, Debug, Default)]
pub struct Pages {
    pub settings: Settings,
    /// As picked on the page, and as it was when it was last shown.
    pub scene: Scene,
    showing: Option<Scene>,
    /// How many times a scene has begun or ended.
    takes: u32,
}

impl Pages {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            ..Self::default()
        }
    }

    /// Show the scene as it is picked, or go back to the voyage.
    pub fn show(&mut self, on: bool) {
        self.showing = on.then_some(self.scene);
        self.takes = self.takes.wrapping_add(1);
    }

    pub fn showing(&self) -> bool {
        self.showing.is_some()
    }

    /// What the porthole is drawn by: the settings, under the scene shown.
    pub fn drawn(&self) -> Settings {
        let mut drawn = self.settings.clone();
        drawn.take = self.takes;
        if let Some(scene) = self.showing {
            drawn.time = scene.time.unwrap_or(drawn.time);
            drawn.weather = scene.weather;
            drawn.showings.cast = scene.cast;
        }
        drawn
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever is picked, in whatever order, the weather comes at the time.
    #[test]
    fn the_time_and_the_weather_go_together() {
        for weather in 0..=WEATHERS.len() {
            for time in 0..TIMES.len() {
                let mut scene = Scene::default();
                scene.choose(0, time);
                scene.choose(1, weather);
                assert_eq!(scene.rows()[1].choice, weather);
                assert!(suits(scene.time, scene.weather));
                scene.choose(0, time);
                assert_eq!(scene.rows()[0].choice, time);
                assert!(suits(scene.time, scene.weather));
            }
        }
    }

    /// Under a weather that is picked every stop has it, at an hour it comes
    /// at, whatever the time is set to.
    #[test]
    fn a_picked_weather_stays_at_its_hours() {
        for time in [
            Time::Auto,
            Time::System,
            Time::Dawn,
            Time::Noon,
            Time::Evening,
            Time::Night,
        ] {
            for w in &WEATHERS {
                let hours = Hours::new(time).under(Some(w.condition));
                for stop in -3..40 {
                    let part = part_of_day(middle_of(hours.of(stop)));
                    assert!(w.when & part != 0, "{} {time:?} {stop}", w.name);
                }
            }
        }
    }

    /// A scene changes what is drawn and not what is saved, and what is set
    /// off stays off in it.
    #[test]
    fn a_scene_leaves_the_settings_alone() {
        let kept = "[showings]\ngulls = \"off\"\nstrikes = \"rare\"";
        let settings: Settings = toml::from_str(kept).unwrap();
        let mut pages = Pages::new(settings.clone());
        pages.scene.choose(0, 4);
        pages.scene.choose(2, 2);
        pages.scene.choose(3, 1);
        pages.scene.choose(4, 3);
        assert_eq!(pages.drawn(), settings);
        pages.show(true);
        let drawn = pages.drawn();
        assert_eq!(drawn.time, Time::Night);
        assert_eq!(drawn.showings.sight(Sight::Gulls), Often::Off);
        assert_eq!(drawn.showings.sight(Sight::Kraken), Often::Off);
        // The cliffs are in its place.
        assert_eq!(drawn.showings.sight(Sight::Lighthouse), Often::Off);
        assert_eq!(drawn.showings.sight(Sight::Ship), Often::Normal);
        assert_eq!(drawn.showings.strikes(), Often::Normal);
        assert_eq!(pages.settings, settings);
        let written = toml::to_string(&drawn.showings).unwrap();
        assert_eq!(written, toml::to_string(&settings.showings).unwrap());
        pages.show(false);
        assert_eq!(pages.drawn().showings, settings.showings);
        assert_eq!(pages.drawn().time, settings.time);
    }
}
