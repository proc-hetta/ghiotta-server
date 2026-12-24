# API types

[← Data model](README.md) · code: `src/models/`, request types in `src/routes/*.rs`

All JSON is `snake_case`. Enums are lowercase strings. The OpenAPI document (feature `openapi`) is generated from
these types with `schemars`; their `///` comments become schema descriptions.

## Overview

```mermaid
classDiagram
    direction LR
    class DeviceState {
        DeviceId id
        String name nullable
        DeviceKind kind
        bool online
        ActionKind[] actions
        optional fields by capability
    }
    class DeviceId {
        <<string>>
        NodeId node_id
        EndpointId endpoint_id
    }
    class Preset {
        i32 id
        String name
        PresetEntry[] devices
    }
    class PresetEntry {
        DeviceId id
        PresetState state
    }
    class PresetState {
        bool on optional
        u8 brightness optional
        PresetColor color optional
        u8 position optional
        u8 tilt optional
        ThermostatMode mode optional
        f64 heating_setpoint optional
        f64 cooling_setpoint optional
        FanMode fan_mode optional
    }
    class DeviceSnapshot {
        u64 seq
        bool connected
        DeviceState[] devices
        Preset[] presets
    }
    class DeviceUpdate {
        u64 seq
        DeviceUpdateKind kind flattened
    }
    class DeviceUpdateKind {
        <<untagged>>
        Device(device)
        Removed(id)
        Connection(connected)
        Preset(preset)
        PresetRemoved(id)
    }
    class Action {
        <<tagged by action>>
    }
    class ActionKind {
        <<enumeration>>
    }
    DeviceState --> DeviceId
    DeviceState --> ActionKind
    Preset *-- PresetEntry
    PresetEntry --> DeviceId
    PresetEntry *-- PresetState
    DeviceSnapshot *-- DeviceState
    DeviceSnapshot *-- Preset
    DeviceUpdate *-- DeviceUpdateKind
    DeviceUpdateKind --> DeviceState
    DeviceUpdateKind --> Preset
    Action ..> ActionKind : strum EnumDiscriminants
```

## `DeviceState`

Absent vs `null`: `Option<T>` fields are omitted when `None`; `Option<Option<T>>` fields are omitted when the device
doesn't have them and `null` when it has them without a value. `name` is always serialized.

| Field | JSON type | Rust | Absent / null |
|---|---|---|---|
| `id` | string `"5:1"` | `DeviceId` | always |
| `name` | string \| null | `Option<String>` (`serialize_always`) | `null` until named |
| `kind` | `light` \| `relay` \| `cover` \| `thermostat` \| `fan` \| `sensor` | `DeviceKind` | always |
| `subtype` | `plug` \| `mounted` \| `air_conditioner` | `Option<DeviceSubtype>` | absent |
| `online` | bool | `bool` | always |
| `on` | bool | `Option<bool>` | absent |
| `power_on_behavior` | `off` \| `on` \| `toggle` \| `previous` \| null | `Option<Option<PowerOnBehavior>>` | absent / null (unknown value) |
| `fade_seconds` | number s | `Option<f64>` | absent |
| `brightness` | 1–100 \| null | `Option<Option<u8>>` | absent / null |
| `color_temperature` | `{kelvin, min_kelvin, max_kelvin}` | `Option<ColorTemperature>` | absent |
| `color` | `{mode: "hs", hue, saturation}` \| `{mode: "xy", x, y}` \| `{mode: "temperature"}` | `Option<Color>` | absent |
| `color_loop` | bool | `Option<bool>` | absent |
| `temperature` | number °C \| null | `Option<Option<f64>>` | absent / null |
| `humidity` | number % \| null | `Option<Option<f64>>` | absent / null |
| `pressure` | integer hPa \| null | `Option<Option<i16>>` | absent / null |
| `illuminance` | number lux \| null | `Option<Option<f64>>` | absent / null |
| `occupied` | bool | `Option<bool>` | absent |
| `contact` | bool (`true` = closed) | `Option<bool>` | absent |
| `leak` | bool (`true` = water) | `Option<bool>` | absent |
| `battery` | 0–100 \| null | `Option<Option<u8>>` | absent / null |
| `position`, `target_position`, `tilt` | 0–100 % open \| null | `Option<Option<u8>>` | absent / null |
| `moving` | bool | `Option<bool>` | absent |
| `mode` | `ThermostatMode` | `Option<ThermostatMode>` | absent |
| `modes` | `ThermostatMode[]` | `Option<Vec<ThermostatMode>>` | absent |
| `heating_setpoint`, `cooling_setpoint` | `{celsius, min, max}` | `Option<Setpoint>` | absent |
| `running` | `idle` \| `heating` \| `cooling` \| `fan` | `Option<ThermostatRunning>` | absent |
| `fan_mode` | `FanMode` | `Option<FanMode>` | absent |
| `fan_modes` | `FanMode[]` | `Option<Vec<FanMode>>` | absent |
| `actions` | `ActionKind[]` | `Vec<ActionKind>` | always (may be empty) |

## Enums

| Enum | Values | Matter mapping |
|---|---|---|
| `DeviceKind` | `light`, `relay`, `cover`, `thermostat`, `fan`, `sensor` (precedence order) | from device types |
| `DeviceSubtype` | `plug`, `mounted`, `air_conditioner` | from device types and their revisions |
| `ThermostatMode` | `off`=0, `auto`=1, `cool`=3, `heat`=4, `emergency_heat`=5, `precooling`=6, `fan_only`=7, `dry`=8, `sleep`=9 | Thermostat `SystemMode`, same numbers (`num_enum`) |
| `FanMode` | `off`=0, `low`=1, `medium`=2, `high`=3, `on`=4, `auto`=5, `smart`=6 | FanControl `FanMode`, same numbers |
| `PowerOnBehavior` | `off`, `on`, `toggle`, `previous` | OnOff `StartUpOnOff` 0/1/2/`null` |
| `ThermostatRunning` | `idle`, `heating`, `cooling`, `fan` | from `ThermostatRunningState` bits |
| `IdentifyEffect` | `blink`, `breathe`, `okay`, `channel_change`, `finish`, `stop` | Identify `EffectIdentifierEnum` 0, 1, 2, 11, 254, 255 |
| `DeviceErrorKind` | `not_found`, `offline`, `unsupported`, `invalid_value`, `busy`, `timeout`, `failed` | see [Error handling](../architecture/error-handling.md) |
| `MatterConnectionState` | `connecting`, `connected`, `disconnected`, `incompatible` | `ConnectionStatus` |

## `Action` / `ActionKind`

`Action` is internally tagged by `action`; `ActionKind` is the same list without values, generated by strum's
`EnumDiscriminants` and named like the tag. Declaration order (also the order of `DeviceState.actions`):

| # | `action` | Fields |
|---:|---|---|
| 1 | `on` | |
| 2 | `off` | |
| 3 | `toggle` | |
| 4 | `on_for` | `seconds: u16` (1–6553) |
| 5 | `set_power_on_behavior` | `power_on_behavior: PowerOnBehavior` |
| 6 | `set_fade` | `seconds: f64` (0–6553.4) |
| 7 | `set_brightness` | `brightness: u8` (1–100) |
| 8 | `set_brightness_only` | `brightness: u8` (1–100) |
| 9 | `set_color_temperature` | `kelvin: u16` |
| 10 | `set_color_hs` | `hue: u16` (0–360), `saturation: u8` (0–100) |
| 11 | `set_color_xy` | `x: f64`, `y: f64` (0–1) |
| 12 | `set_color_loop` | `active: bool` |
| 13 | `identify` | `seconds: u16` |
| 14 | `trigger_effect` | `effect: IdentifyEffect` |
| 15 | `open` | |
| 16 | `close` | |
| 17 | `stop` | |
| 18 | `set_position` | `position: u8` (0–100) |
| 19 | `set_tilt` | `tilt: u8` (0–100) |
| 20 | `set_mode` | `mode: ThermostatMode` |
| 21 | `set_heating_setpoint` | `celsius: f64` |
| 22 | `set_cooling_setpoint` | `celsius: f64` |
| 23 | `set_fan_mode` | `fan_mode: FanMode` |

## Presets

`PresetColor` is tagged by `mode`: `{mode: "temperature", kelvin}`, `{mode: "hs", hue, saturation}`,
`{mode: "xy", x, y}`. Note it differs from `DeviceState.color`, whose `temperature` variant has no value (the value
is in `color_temperature`).

## Events

`DeviceEvent` is untagged: the SSE `event:` name says which shape `data` has.

| SSE event | `data` type | JSON |
|---|---|---|
| `snapshot` | `DeviceSnapshot` | `{seq, connected, devices, presets}` |
| `device` | `DeviceUpdate` | `{seq, device}` |
| `removed` | `DeviceUpdate` | `{seq, id}` |
| `connection` | `DeviceUpdate` | `{seq, connected}` |
| `preset` | `DeviceUpdate` | `{seq, preset}` |
| `preset_removed` | `DeviceUpdate` | `{seq, id}` (preset id, a number) |

## Other responses

| Type | JSON |
|---|---|
| `MatterStatus` | `{state, reason, server: {schema_version, min_supported_schema_version, sdk_version, fabric_id, compressed_fabric_id, wifi_credentials_set, thread_credentials_set, bluetooth_enabled} \| null}`; fabric ids are 16-digit hex strings |
| `AuthorizedDevice` | `{id, name, admin, enabled}` (never the token or its hash) |
| `CommissionedNode` | `{node_id, devices: DeviceState[], name_conflict}` |
| `AppliedPreset` | `{results: [{id, error: null \| {kind: DeviceErrorKind, message}}]}` |
| problem | `{status, title, detail?}` (`application/problem+json`) |

## Request types

| Type | Fields |
|---|---|
| `DeviceName` | `name` (1–64) |
| `NewPreset` | `name` (1–64), `devices: DeviceId[]` (≥ 1) |
| `PresetChange` | `name?` (1–64), `devices?: DeviceId[]` (≥ 1) |
| `CommissionRequest` | `code`, `name?` (1–60), `wifi?: {ssid (1–32), password}`, `thread_dataset?` (≥ 2), `ip_address?` |
| `NewAuthorizedDevice` | `name` (5–30), `admin`, `token: UUID` |
| `PatchAuthorizedDevice` | `name?` (5–30), `admin?`, `enabled?` |
