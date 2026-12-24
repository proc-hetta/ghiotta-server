# Actions

[← Features](README.md) · algorithm: [Actions and presets](../algorithms/actions-and-presets.md)

`POST /devices/{id}/actions` sends one high-level action to a device, in the API's units. The body is tagged by
`action`. The server answers **202 Accepted** (no body) as soon as the device has **accepted** the command; the new
state follows on the [event stream](event-stream.md) and in `GET /devices/{id}` when the device reports it.

```mermaid
sequenceDiagram
    autonumber
    participant C as Client
    participant API as ghiotta-server
    participant M as matterjs-server
    participant D as Device

    C->>API: POST /devices/7:1/actions {"action":"set_brightness","brightness":40}
    API->>API: supported? value valid? convert 40 % → level
    API->>M: device_command moveToLevelWithOnOff {level: 101}
    M->>D: Invoke
    D-->>M: status SUCCESS
    M-->>API: result null
    API-->>C: 202 Accepted
    D-->>M: report CurrentLevel = 101, OnOff = true
    M-->>API: attribute_updated × 2
    Note over API: hub batches for 75 ms
    API-->>C: SSE event: device {…"brightness":40,"on":true…}
```

## Catalogue

| `action` | Fields | Kinds | Matter | Notes |
|---|---|---|---|---|
| `on` | | light, relay, AC, fan with OnOff | OnOff `on` | |
| `off` | | same | OnOff `off` | |
| `toggle` | | same | OnOff `toggle` | |
| `on_for` | `seconds` 1–6553 | lights, relays with Lighting feature | OnOff `onWithTimedOff` | On now, off after at least `seconds`. The device keeps the timer. |
| `set_power_on_behavior` | `power_on_behavior`: `off`, `on`, `toggle`, `previous` | devices reporting `StartUpOnOff` | write OnOff `StartUpOnOff` | `previous` writes `null`. |
| `set_fade` | `seconds` 0–6553.4 | devices reporting `OnOffTransitionTime` | write LevelControl `OnOffTransitionTime` | To the tenth of a second. Clears `OnTransitionTime` and `OffTransitionTime`, which would win over it. Also the fade of brightness changes, presets included. |
| `set_brightness` | `brightness` 1–100 | dimmable | LevelControl `moveToLevelWithOnOff` | **Also switches the device on**, and never off: see [1 %](#smooth-on-and-off). Fades over `fade_seconds` if the device has it, else in its own way. |
| `set_brightness_only` | `brightness` 1–100 | dimmable | LevelControl `moveToLevel` with ExecuteIfOff | Doesn't switch on or off; a light that is off shows it when it next turns on. Fades like `set_brightness`. |
| `set_color_temperature` | `kelvin` > 15 | CT lights | ColorControl `moveToColorTemperature` | Clamped to the light's physical range. Applied even while off. |
| `set_color_hs` | `hue` 0–360, `saturation` 0–100 | HS lights | ColorControl `moveToHueAndSaturation` | 360° = 0°. Applied even while off. |
| `set_color_xy` | `x`, `y` 0–1 | XY lights | ColorControl `moveToColor` | CIE 1931. Applied even while off. |
| `set_color_loop` | `active`: bool | lights with the ColorLoop feature | ColorControl `colorLoopSet` | One turn of the hues in 25 s. Applied even while off. See [Colour loop](#colour-loop). |
| `identify` | `seconds` (0 stops) | devices with Identify | Identify `identify` | |
| `trigger_effect` | `effect`: `blink`, `breathe`, `okay`, `channel_change`, `finish`, `stop` | only if the device lists the command | Identify `triggerEffect` | `finish` ends after the current cycle, `stop` at once. |
| `open` | | covers | WindowCovering `upOrOpen` | |
| `close` | | covers | WindowCovering `downOrClose` | |
| `stop` | | covers | WindowCovering `stopMotion` | |
| `set_position` | `position` 0–100 (% open) | covers with lift position | WindowCovering `goToLiftPercentage` | Converted to hundredths **closed**. |
| `set_tilt` | `tilt` 0–100 (% open) | covers with tilt position | WindowCovering `goToTiltPercentage` | |
| `set_mode` | `mode`, one of the device's `modes` | thermostats | write Thermostat `SystemMode` | 422 for a mode not in `modes`. |
| `set_heating_setpoint` | `celsius` | thermostats with heating | write `OccupiedHeatingSetpoint` | Clamped to `Min/MaxHeatSetpointLimit` (default 7–30 °C). |
| `set_cooling_setpoint` | `celsius` | thermostats with cooling | write `OccupiedCoolingSetpoint` | Clamped to `Min/MaxCoolSetpointLimit` (default 16–32 °C). |
| `set_fan_mode` | `fan_mode`, one of the device's `fan_modes` | fans, ACs | write FanControl `FanMode` | 422 for a mode not in `fan_modes`. |

## Smooth on and off

To switch a light smoothly, send `on` and `off` (or `toggle`): with LevelControl on the same endpoint, Matter has the
device itself fade over `OnOffTransitionTime` and then put back the level it had (Application Clusters § 1.6.4.1.1).
Fading by level instead loses the brightness: `moveToLevelWithOnOff` to the minimum switches the light off **at** the
minimum, and that is where the next `on` finds it. For the same reason `set_brightness` never goes below one step above
the minimum: 1 % is the lowest light, not off.

- `OnOffTransitionTime` is optional. Without it there is no `fade_seconds`, and the device fades in its own way or not
  at all.
- A device with a fixed `OnLevel` comes back at that level, not at the last one.
- **Don't switch again while a fade is running.** The specification has an interrupted fade keep the original level, but
  the reference firmware (connectedhomeip, checked at 1.5.0) stores the level it was at: `off` during a fade-in makes
  the light come back dimmer, and `on` during a fade-out is ignored.

## Colour loop

`set_color_loop` with `active: true` has the light cycle through all the hues by itself, until `active: false` or until
another colour is set.

- The loop only turns the hue, so a light showing white (or in XY or colour temperature mode) is first given full
  saturation. A light already showing a hue keeps its saturation.
- **Stopping doesn't bring the white back.** Matter restores only the hue from before the loop: a light that was white
  is left on a saturated colour. Set the colour temperature instead of stopping the loop to go back to white.
- A preset doesn't save the loop, only the colour of the moment; applying it stops the loop.

## Validation rules

```mermaid
flowchart TD
    req["POST /devices/{id}/actions"] --> parse{"body parses<br/>as Action?"}
    parse -->|"no"| e4xx["400 / 415 / 422 (axum)"]
    parse -->|"yes"| known{"node in cache and<br/>endpoint is a device?"}
    known -->|"no"| e404["404 not_found"]
    known -->|"yes"| reach{"bridge says<br/>Reachable = false?"}
    reach -->|"yes"| e503u["503 offline (Unreachable)"]
    reach -->|"no"| sup{"action in the<br/>device's actions?"}
    sup -->|"no"| e422u["422 unsupported"]
    sup -->|"yes"| dom{"value inside<br/>its domain?"}
    dom -->|"no"| e422v["422 invalid_value"]
    dom -->|"yes"| clamp["clamp to the device's own range<br/>(level, mireds, setpoint limits)"]
    clamp --> send["device_command / write_attribute"]
    send --> res{"result"}
    res -->|"success"| ok["202"]
    res -->|"error"| map["mapped by DeviceErrorKind<br/>404 / 422 / 503 / 504 / 502"]
```

- **Out of domain → rejected:** brightness 0 or 101, hue 361, x 1.5, a position above 100, `on_for` 0 seconds, a
  temperature that doesn't fit Matter's `int16` hundredths, a mode the device doesn't offer.
- **Inside the domain but outside the device's range → clamped:** 1500 K on a 2000–6500 K bulb becomes 2000 K;
  35 °C on a thermostat limited to 30 °C becomes 30 °C.
- **`actions` is the contract.** Anything not listed in the device's `actions` is refused with 422 before contacting
  it, so the device-status mappings (e.g. `UNSUPPORTED_COMMAND`) are only a safety net.

## Semantics worth knowing

- **202 means accepted, not done.** A light with a transition reports intermediate levels about once per second;
  the event stream shows them, batched.
- **A timeout doesn't mean nothing happened** (504): the device may still have executed the command. The server
  never retries state-changing commands; the client decides.
- **Colour while off.** Colour commands carry ExecuteIfOff, so a preset can set the colour first and then the level
  without a flash of the old colour.
- **Thermostat setpoints and the mode are attribute writes**, not commands; the device answers with a per-path
  status (`CONSTRAINT_ERROR` → 422).
