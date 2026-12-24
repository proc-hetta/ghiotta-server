# Capabilities

[← Algorithms](README.md) · code: `src/devices/capabilities.rs`, `MatterNode::accepts` in `src/matter/protocol.rs`

`supports(node, endpoint, ActionKind)` decides whether a device accepts an action. The same function fills
`DeviceState.actions` and guards `POST /devices/{id}/actions` (422 `unsupported` before anything is sent), so what a
client sees listed is exactly what it may send.

matterjs-server has no "capabilities" command. Capabilities are each cluster's global attributes, present in the node
dump like the rest: `AcceptedCommandList` (0xFFF9), `AttributeList` (0xFFFB), `FeatureMap` (0xFFFC).

## Decision

```mermaid
flowchart TD
    a(["supports(node, ep, action)"]) --> t{"action sends a command<br/>or writes an attribute?"}
    t -->|"writes an attribute<br/>(set_power_on_behavior, set_fade, set_mode,<br/>set_*_setpoint, set_fan_mode)"| has["has the attribute?"]
    t -->|"trigger_effect"| listed{"AcceptedCommandList<br/>of Identify readable?"}
    listed -->|"yes"| inl["command in the list?"]
    listed -->|"no / malformed"| no["false (optional, no attribute of its own)"]
    t -->|"other command"| acl{"AcceptedCommandList<br/>of the command's cluster<br/>readable?"}
    acl -->|"yes"| inl2["command id in the list?"]
    acl -->|"no / malformed (logged once)"| fb["has the fallback attribute?"]
```

`accepts::<Command, FallbackAttribute>` reads the list first and falls back to the attribute that the command's
cluster feature brings. Each optional cluster feature brings its own attributes, so attribute presence is a reliable
proxy and `FeatureMap` isn't needed.

## Table

| `ActionKind` | Command (cluster · id) | Fallback when the list is missing |
|---|---|---|
| `on` | OnOff · `on` 0x01 | OnOff `OnOff` |
| `off` | OnOff · `off` 0x00 | OnOff `OnOff` |
| `toggle` | OnOff · `toggle` 0x02 | OnOff `OnOff` |
| `on_for` | OnOff · `onWithTimedOff` 0x42 | OnOff `OnTime` (Lighting feature) |
| `set_brightness` | LevelControl · `moveToLevelWithOnOff` 0x04 | `CurrentLevel` |
| `set_brightness_only` | LevelControl · `moveToLevel` 0x00 | `CurrentLevel` |
| `set_color_temperature` | ColorControl · `moveToColorTemperature` 0x0A | `ColorTemperatureMireds` |
| `set_color_hs` | ColorControl · `moveToHueAndSaturation` 0x06 | `CurrentHue` |
| `set_color_xy` | ColorControl · `moveToColor` 0x07 | `CurrentX` |
| `set_color_loop` | ColorControl · `colorLoopSet` 0x44 | `ColorLoopActive` |
| `identify` | Identify · `identify` 0x00 | `IdentifyTime` |
| `trigger_effect` | Identify · `triggerEffect` 0x40 | — (listed only if the list has it) |
| `open` / `close` / `stop` | WindowCovering · `upOrOpen` 0x00 / `downOrClose` 0x01 / `stopMotion` 0x02 | `OperationalStatus` |
| `set_position` | WindowCovering · `goToLiftPercentage` 0x05 | `CurrentPositionLiftPercent100ths` |
| `set_tilt` | WindowCovering · `goToTiltPercentage` 0x08 | `CurrentPositionTiltPercent100ths` |
| `set_power_on_behavior` | write OnOff `StartUpOnOff` | presence of `StartUpOnOff` |
| `set_fade` | write LevelControl `OnOffTransitionTime` | presence of it |
| `set_mode` | write Thermostat `SystemMode` | presence of `SystemMode` |
| `set_heating_setpoint` | write `OccupiedHeatingSetpoint` | presence of it |
| `set_cooling_setpoint` | write `OccupiedCoolingSetpoint` | presence of it |
| `set_fan_mode` | write FanControl `FanMode` | presence of it |

## Why a fallback at all

Some devices (and older firmware) don't report `AcceptedCommandList`. Without a fallback they would show no actions.
The fallback is conservative: it lists only commands the matching feature makes **mandatory**.

## Safety net

If a listed action is still refused, the device status maps to the same answer: `UNSUPPORTED_COMMAND`,
`UNSUPPORTED_CLUSTER`, `UNSUPPORTED_ENDPOINT` → `unsupported` (422). matterjs-server itself refuses a `command_name`
the endpoint doesn't offer with `InvalidArguments` (8) before sending; ghiotta-server treats that as its own bug
(500), which the capability check is there to prevent.
