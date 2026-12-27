# Home Assistant: sleep, wake and power by presence

The display can be driven from Home Assistant over MQTT, so a presence sensor
already in Home Assistant (for example an mmWave sensor on an ESP32 with
ESPHome) can put it to sleep when the room is empty, wake it when someone comes
in, and after a long absence shut the Pi down and cut its power with a smart
plug.

## What appears in Home Assistant

With MQTT discovery (on by default in Home Assistant's MQTT integration) the
display shows up by itself as a device, **Spotify Round**, with:

| Entity | What it does |
| --- | --- |
| `switch` **Display** | Off: the screen goes black, nothing is rendered or animated, and `display_off_command` runs (to turn the panel itself off). On: back to the player. A touch on the sleeping screen wakes it too, and the switch follows. |
| `button` **Shut down** | Shuts the Pi down cleanly (`shutdown_command`, default `systemctl poweroff`). |

Both are *unavailable* while the app is not running: it reports `offline` as
it shuts down, and the broker reports it for a connection that drops.

## Setting it up

1. In Home Assistant, install the **Mosquitto broker** add-on (or use any MQTT
   broker) and the **MQTT** integration, and create a user for the display
   (Settings → People → Users, or the add-on's logins).
2. On the Pi, in `~/.config/spotify-round/config.toml`:

   ```toml
   [home_assistant]
   mqtt_host = "homeassistant.local"   # or its IP address
   mqtt_username = "spotify-round"
   mqtt_password = "…"
   # Turn the panel off as well as blanking it (labwc / Wayland):
   display_off_command = ["wlr-randr", "--output", "HDMI-A-1", "--off"]
   display_on_command  = ["wlr-randr", "--output", "HDMI-A-1", "--on"]
   ```

   `wlr-randr` with no arguments lists the output names. Leave the two display
   commands out to only blank the screen.
3. Restart the app. The device appears under Settings → Devices → MQTT.
4. Shutting down from the app needs the user it runs as to be allowed to power
   off. A user logged in on the Pi's own console usually is. If the log says
   the shutdown command failed, allow it without a password:

   ```sh
   echo "$USER ALL=(root) NOPASSWD: /usr/bin/systemctl poweroff" | sudo tee /etc/sudoers.d/spotify-round-poweroff
   ```

   and set `shutdown_command = ["sudo", "-n", "systemctl", "poweroff"]`.

## Powering it back on: a smart plug

A Pi 5 can't switch itself on. Put it, and the display if it has its own
supply, on a smart plug. Home Assistant shuts the Pi down, waits until it is
off, then switches the plug off; switching the plug on boots it, and the app
starts awake.

## The automation

Replace the entity ids with yours: `binary_sensor.living_room_presence` for
the mmWave sensor and `switch.pi_plug` for the smart plug. The display's
entities are named after the device, e.g. `switch.spotify_round_display` and
`button.spotify_round_shut_down`.

```yaml
alias: Spotify Round follows presence
mode: restart
triggers:
  - trigger: state
    entity_id: binary_sensor.living_room_presence
    to: "on"
    id: here
  - trigger: state
    entity_id: binary_sensor.living_room_presence
    to: "off"
    for: { minutes: 10 }
    id: gone_a_while
  - trigger: state
    entity_id: binary_sensor.living_room_presence
    to: "off"
    for: { hours: 3 }
    id: gone_for_long
actions:
  - choose:
      - conditions: { condition: trigger, id: here }
        sequence:
          - if:
              - condition: state
                entity_id: switch.pi_plug
                state: "off"
            then:
              - action: switch.turn_on
                target: { entity_id: switch.pi_plug }
            else:
              - action: switch.turn_on
                target: { entity_id: switch.spotify_round_display }
      - conditions: { condition: trigger, id: gone_a_while }
        sequence:
          - action: switch.turn_off
            target: { entity_id: switch.spotify_round_display }
      - conditions: { condition: trigger, id: gone_for_long }
        sequence:
          - action: button.press
            target: { entity_id: button.spotify_round_shut_down }
          # Wait for the app to go, then for the Pi to finish halting.
          - wait_template: "{{ is_state('switch.spotify_round_display', 'unavailable') }}"
            timeout: { minutes: 2 }
          - delay: { seconds: 30 }
          - action: switch.turn_off
            target: { entity_id: switch.pi_plug }
```

Tune the two delays to taste. Waking from sleep takes about a second; booting
from the plug takes the Pi's boot time plus the first scene's start-up.
