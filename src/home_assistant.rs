//! Home Assistant, over MQTT: the display shows up in Home Assistant by
//! itself (MQTT discovery) as a device with
//!
//! - a **Display** switch: off puts the display to sleep (black, nothing
//!   rendered, and `display_off_command` run, to turn the panel off), on
//!   wakes it; a tap on the sleeping screen wakes it too, and the switch
//!   follows;
//! - a **Shut down** button: the Pi shuts down cleanly
//!   (`shutdown_command`), so an automation can then cut its power with a
//!   smart plug, and power it on again to boot it;
//! - its availability: online while the app runs, offline (the broker's
//!   last will) once it has gone.
//!
//! Configured in `config.toml`'s `[home_assistant]` table; with no
//! `mqtt_host` there, none of this runs. See docs/home-assistant.md for the
//! automation that drives it from a presence sensor.

use std::time::Duration;

use rumqttc::{AsyncClient, Event, LastWill, MqttOptions, Packet, QoS};
use serde::Deserialize;
use tokio::sync::watch;

/// The `[home_assistant]` table of `config.toml`.
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize)]
pub struct Config {
    /// The MQTT broker, e.g. Home Assistant's own address with the
    /// Mosquitto add-on. Unset: no Home Assistant link.
    #[serde(default)]
    pub mqtt_host: Option<String>,
    #[serde(default)]
    pub mqtt_port: Option<u16>,
    #[serde(default)]
    pub mqtt_username: Option<String>,
    #[serde(default)]
    pub mqtt_password: Option<String>,
    /// Home Assistant's discovery prefix (its default, `homeassistant`).
    #[serde(default)]
    pub discovery_prefix: Option<String>,
    /// The device's id in topics and Home Assistant: letters, digits, `_`
    /// and `-`. Defaults to `spotify_round_<hostname>`.
    #[serde(default)]
    pub node_id: Option<String>,
    /// The device's name in Home Assistant.
    #[serde(default)]
    pub name: Option<String>,
    /// Run to shut the machine down. Default `systemctl poweroff`.
    #[serde(default)]
    pub shutdown_command: Option<Vec<String>>,
    /// Run when the display goes to sleep and wakes, to turn the panel
    /// itself off and on (e.g. `["wlr-randr", "--output", "HDMI-A-1",
    /// "--off"]`). Unset: the screen is only made black.
    #[serde(default)]
    pub display_off_command: Option<Vec<String>>,
    #[serde(default)]
    pub display_on_command: Option<Vec<String>>,
}

/// The topics of one device.
struct Topics {
    node: String,
    status: String,
    display_set: String,
    display_state: String,
    shutdown: String,
    discovery_prefix: String,
}

impl Topics {
    fn new(node: &str, discovery_prefix: &str) -> Self {
        let base = format!("spotify-round/{node}");
        Self {
            node: node.to_owned(),
            status: format!("{base}/status"),
            display_set: format!("{base}/display/set"),
            display_state: format!("{base}/display/state"),
            shutdown: format!("{base}/shutdown/press"),
            discovery_prefix: discovery_prefix.trim_end_matches('/').to_owned(),
        }
    }

    /// The discovery messages: topic and retained JSON for each entity.
    fn discovery(&self, name: &str) -> Vec<(String, String)> {
        let device = serde_json::json!({
            "identifiers": [self.node],
            "name": name,
            "manufacturer": "Spotify Round",
            "model": "Round display",
            "sw_version": env!("CARGO_PKG_VERSION"),
        });
        let display = serde_json::json!({
            "name": "Display",
            "unique_id": format!("{}_display", self.node),
            "command_topic": self.display_set,
            "state_topic": self.display_state,
            "payload_on": "ON",
            "payload_off": "OFF",
            "availability_topic": self.status,
            "icon": "mdi:monitor",
            "device": device,
        });
        let shutdown = serde_json::json!({
            "name": "Shut down",
            "unique_id": format!("{}_shutdown", self.node),
            "command_topic": self.shutdown,
            "payload_press": "PRESS",
            "availability_topic": self.status,
            "icon": "mdi:power",
            "device": device,
        });
        vec![
            (
                format!(
                    "{}/switch/{}/display/config",
                    self.discovery_prefix, self.node
                ),
                display.to_string(),
            ),
            (
                format!(
                    "{}/button/{}/shutdown/config",
                    self.discovery_prefix, self.node
                ),
                shutdown.to_string(),
            ),
        ]
    }
}

/// What Home Assistant asked for.
pub enum Command {
    Display(bool),
    Shutdown,
}

/// `node_id`, or one made of the hostname: lowercase letters, digits and
/// `_` only, as Home Assistant's ids are.
fn node_id(config: &Config) -> String {
    let raw = config.node_id.clone().unwrap_or_else(|| {
        let host = std::fs::read_to_string("/etc/hostname").unwrap_or_default();
        format!("spotify_round_{}", host.trim())
    });
    let id: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let id = id.trim_end_matches('_').to_owned();
    if id.is_empty() {
        "spotify_round".to_owned()
    } else {
        id
    }
}

/// Connect, announce the device, and hand each command to `command`; the
/// display's state is published whenever `awake` changes. Reconnects for
/// as long as the app runs. Returns at once (doing nothing) without a
/// broker configured.
pub fn spawn(
    runtime: &tokio::runtime::Handle,
    config: Config,
    awake: watch::Receiver<bool>,
    command: impl Fn(Command) + Send + Sync + 'static,
) {
    let Some(host) = config.mqtt_host.clone().filter(|h| !h.trim().is_empty()) else {
        return;
    };
    let node = node_id(&config);
    let topics = Topics::new(
        &node,
        config
            .discovery_prefix
            .as_deref()
            .unwrap_or("homeassistant"),
    );
    let name = config
        .name
        .clone()
        .unwrap_or_else(|| "Spotify Round".to_owned());
    let mut options = MqttOptions::new(node.clone(), host.trim(), config.mqtt_port.unwrap_or(1883));
    options.set_keep_alive(Duration::from_secs(30));
    options.set_last_will(LastWill::new(
        &topics.status,
        "offline",
        QoS::AtLeastOnce,
        true,
    ));
    if let Some(user) = &config.mqtt_username {
        options.set_credentials(user, config.mqtt_password.clone().unwrap_or_default());
    }
    let (client, mut events) = AsyncClient::new(options, 16);
    tracing::info!(%host, %node, "connecting to Home Assistant over MQTT");

    // The display's state, published as it changes (and on each connect).
    {
        let client = client.clone();
        let topic = topics.display_state.clone();
        let awake = awake.clone();
        runtime.spawn(async move {
            let mut awake = awake;
            while awake.changed().await.is_ok() {
                let on = *awake.borrow_and_update();
                let _ = client
                    .publish(
                        &topic,
                        QoS::AtLeastOnce,
                        true,
                        if on { "ON" } else { "OFF" },
                    )
                    .await;
            }
        });
    }

    let state = awake.clone();
    runtime.spawn(async move {
        loop {
            match events.poll().await {
                Ok(Event::Incoming(Packet::ConnAck(_))) => {
                    tracing::info!("connected to Home Assistant");
                    for (topic, payload) in topics.discovery(&name) {
                        let _ = client.publish(topic, QoS::AtLeastOnce, true, payload).await;
                    }
                    let _ = client
                        .publish(&topics.status, QoS::AtLeastOnce, true, "online")
                        .await;
                    let _ = client
                        .publish(
                            &topics.display_state,
                            QoS::AtLeastOnce,
                            true,
                            if *state.borrow() { "ON" } else { "OFF" },
                        )
                        .await;
                    let _ = client
                        .subscribe(&topics.display_set, QoS::AtLeastOnce)
                        .await;
                    let _ = client.subscribe(&topics.shutdown, QoS::AtLeastOnce).await;
                }
                Ok(Event::Incoming(Packet::Publish(message))) => {
                    let payload = String::from_utf8_lossy(&message.payload).trim().to_owned();
                    if message.topic == topics.display_set {
                        match payload.as_str() {
                            "ON" => command(Command::Display(true)),
                            "OFF" => command(Command::Display(false)),
                            other => tracing::warn!(other, "unknown display command"),
                        }
                    } else if message.topic == topics.shutdown && payload == "PRESS" {
                        // Said before going: the will is only sent for a
                        // connection that drops.
                        let _ = client
                            .publish(&topics.status, QoS::AtLeastOnce, true, "offline")
                            .await;
                        command(Command::Shutdown);
                    }
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!(%err, "lost the MQTT broker; retrying in 10 s");
                    tokio::time::sleep(Duration::from_secs(10)).await;
                }
            }
        }
    });
}

/// Run `command`, logging how it went; nothing for an empty one.
pub fn run_command(what: &str, command: &[String]) {
    let Some((program, args)) = command.split_first() else {
        return;
    };
    match std::process::Command::new(program).args(args).status() {
        Ok(status) if status.success() => tracing::info!(what, ?command, "ran"),
        Ok(status) => tracing::warn!(what, ?command, %status, "failed"),
        Err(err) => tracing::warn!(what, ?command, %err, "could not run"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_ids_are_safe_for_home_assistant() {
        let with = |id: &str| Config {
            node_id: Some(id.to_owned()),
            ..Config::default()
        };
        assert_eq!(node_id(&with("Living Room.Pi")), "living_room_pi");
        assert_eq!(node_id(&with("  ")), "spotify_round");
        assert_eq!(node_id(&with("round-1")), "round-1");
    }

    #[test]
    fn discovery_announces_a_switch_and_a_button() {
        let topics = Topics::new("round", "homeassistant/");
        let messages = topics.discovery("Spotify Round");
        assert_eq!(messages[0].0, "homeassistant/switch/round/display/config");
        assert_eq!(messages[1].0, "homeassistant/button/round/shutdown/config");
        let display: serde_json::Value = serde_json::from_str(&messages[0].1).unwrap();
        assert_eq!(display["command_topic"], "spotify-round/round/display/set");
        assert_eq!(display["availability_topic"], "spotify-round/round/status");
        assert_eq!(display["device"]["identifiers"][0], "round");
    }
}
