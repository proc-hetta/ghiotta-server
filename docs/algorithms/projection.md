# Projection

[← Algorithms](README.md) · code: `src/devices/projection.rs`, `src/devices/attributes.rs`

`projection::devices(node, connected)` is a **pure function** from a cached Matter node to its devices: no I/O, no
state (apart from the once-per-path log of malformed values). The hub calls it on every flush; commissioning calls it
on the node it just received.

## Endpoint to device

```mermaid
flowchart TD
    n(["node"]) --> eps["endpoints = every endpoint with a Descriptor DeviceTypeList<br/>(BTreeSet: ascending order)"]
    eps --> ep["for each endpoint"]
    ep --> dtl{"DeviceTypeList<br/>readable?"}
    dtl -->|"no / malformed"| skip["not a device"]
    dtl -->|"yes"| kinds["kinds = device types mapped to a kind"]
    kinds --> any{"any kind?"}
    any -->|"no (RootNode, Aggregator,<br/>BridgedNode, ElectricalSensor…)"| skip
    any -->|"yes"| min["kind = min(kinds) by precedence<br/>light #lt; relay #lt; cover #lt; thermostat #lt; fan #lt; sensor"]
    min --> fields["read every optional field<br/>from the attributes present"]
    fields --> actions["actions = every ActionKind that supports() accepts"]
    actions --> ready{"is_ready?"}
    ready -->|"no"| skip
    ready -->|"yes"| dev["DeviceState"]
```

### Readiness

An endpoint without its kind's main attribute isn't usable yet (e.g. mid-interview) and is skipped; it appears when
the attribute arrives.

| Kind | Ready when |
|---|---|
| light, relay | `on` present |
| cover | `moving` present (OperationalStatus) |
| thermostat | `modes` present (SystemMode) |
| fan | `fan_modes` present (FanMode) |
| sensor | any of `temperature`, `humidity`, `pressure`, `illuminance`, `occupied`, `contact`, `leak` |

## Reading attributes

```mermaid
flowchart LR
    q["attribute::#lt;A#gt;(node, ep)"] --> k{"path ep/cluster/attr<br/>in node.attributes?"}
    k -->|"no"| none["None (absent)"]
    k -->|"yes"| de{"deserializes<br/>as A::Value?"}
    de -->|"no"| log["log once per (node, path)<br/>→ None"]
    de -->|"yes"| val["Some(value)"]
```

Three helpers express the API's "absent vs null" distinction (`DeviceState` uses `Option<Option<T>>` for readings,
serialized with `serde_with::skip_serializing_none`):

| Helper | Absent attribute | Present, `null` or malformed | Present with a value |
|---|---|---|---|
| `has::<A>` | `false` | `true` | `true` |
| `attribute::<A>` | `None` | `None` | `Some(v)` |
| `reading::<A>(convert)` (nullable attributes) | `None` → field omitted | `Some(None)` → `null` | `Some(Some(convert(v)))` |

## Field derivations

| Field | Derivation |
|---|---|
| `online` | `connected && node.available && reachable(node, ep)` |
| `subtype` | by kind and the types' revisions, see [Subtypes](../features/devices.md#subtypes) |
| `on` | OnOff `OnOff` |
| `power_on_behavior` | present iff `StartUpOnOff` present; `null` → `previous`; 0/1/2 → `off`/`on`/`toggle`; unknown → `null` |
| `fade_seconds` | `OnOffTransitionTime` ÷ 10; `OnTransitionTime` and `OffTransitionTime`, which win over it, are ignored |
| `brightness` | `reading(CurrentLevel, level_to_percent(·, MinLevel or 1, MaxLevel or 254))` |
| `color_temperature` | needs `ColorTemperatureMireds` and both physical limits: `kelvin = K(mireds)`, `min_kelvin = K(max mireds)`, `max_kelvin = K(min mireds)` (more mireds = warmer) |
| `color` | only if `CurrentHue` or `CurrentX` present; by `ColorMode`: 0 → HS from hue/saturation (the hue from `EnhancedCurrentHue` while `color_loop`, as some lights don't keep `CurrentHue` in step then), 1 → XY, 2 → `temperature`; unknown mode → absent |
| `color_loop` | `ColorLoopActive != 0` |
| `temperature` | TemperatureMeasurement `MeasuredValue` ÷ 100, else Thermostat `LocalTemperature` ÷ 100 |
| `humidity` | `MeasuredValue` ÷ 100 |
| `pressure` | `MeasuredValue` unchanged (0.1 kPa = hPa) |
| `illuminance` | `10^((v − 1) / 10000)`, 1 decimal; 0 → 0 |
| `occupied` | `Occupancy & OCCUPIED` |
| `contact` / `leak` | BooleanState `StateValue`, only when the endpoint's types include ContactSensor / WaterLeakDetector |
| `battery` | PowerSource `BatPercentRemaining` on the endpoint, else on endpoint 0: `ceil(min(v, 200) / 2)` |
| `position`, `target_position`, `tilt` | `100 − round(hundredths_closed / 100)` |
| `moving` | `OperationalStatus & 0b11 != Stopped` |
| `mode` | `SystemMode` converted to `ThermostatMode` (same numeric values); unknown → absent |
| `modes` | see below |
| `heating_setpoint`, `cooling_setpoint` | `{celsius, min, max}` from the setpoint and its limits, ÷ 100; default limits heat 7–30 °C, cool 16–32 °C |
| `running` | `ThermostatRunningState`: heat bits → `heating`, else cool bits → `cooling`, else fan bits → `fan`, else `idle` |
| `fan_mode`, `fan_modes` | FanControl `FanMode`; modes by `FanModeSequence` |
| `actions` | [Capabilities](capabilities.md) |

### Thermostat modes

```mermaid
flowchart TD
    s{"ControlSequenceOfOperation"} -->|"CoolingOnly, CoolingWithReheat"| c["heat = false, cool = true"]
    s -->|"HeatingOnly, HeatingWithReheat"| h["heat = true, cool = false"]
    s -->|"CoolingAndHeating(+WithReheat)"| hc["heat = true, cool = true"]
    s -->|"unknown or absent"| by["heat = has OccupiedHeatingSetpoint<br/>cool = has OccupiedCoolingSetpoint"]
    c --> auto
    h --> auto
    hc --> auto
    by --> auto["auto = heat AND cool AND has MinSetpointDeadBand"]
    auto --> out["modes = off + heat? + cool? + auto?"]
```

### Bridge reachability

```mermaid
flowchart TD
    r(["reachable(node, ep)"]) --> own{"Reachable (57/17)<br/>on ep?"}
    own -->|"true / false"| ret["that value"]
    own -->|"absent"| parent{"an endpoint whose PartsList<br/>contains ep has Reachable?"}
    parent -->|"yes"| ret2["its value (composed bridged device)"]
    parent -->|"no"| t["true (not behind a bridge)"]
```

## Example

Node dump (abridged) → devices:

```json
{"node_id": 7, "available": true, "attributes": {
  "0/29/0": [{"0": 22, "1": 1}],
  "1/29/0": [{"0": 269, "1": 4}],
  "1/6/0": true, "1/6/16387": null,
  "1/8/0": 152, "1/8/2": 1, "1/8/3": 254,
  "1/768/7": 370, "1/768/8": 2, "1/768/16395": 153, "1/768/16396": 500,
  "1/768/3": 24939, "1/768/4": 24701,
  "1/768/65529": [7, 10], "1/6/65529": [0, 1, 2, 64, 65, 66], "1/8/65529": [0, 1, 2, 3, 4, 5, 6, 7]
}}
```

```json
[{"id": "7:1", "name": null, "kind": "light", "online": true, "on": true, "power_on_behavior": "previous",
  "brightness": 60, "color_temperature": {"kelvin": 2703, "min_kelvin": 2000, "max_kelvin": 6536},
  "color": {"mode": "temperature"},
  "actions": ["on", "off", "toggle", "on_for", "set_power_on_behavior", "set_brightness", "set_brightness_only",
              "set_color_temperature", "set_color_xy"]}]
```

Endpoint 0 is a RootNode: not a device. `set_color_hs` is missing because ColorControl's `AcceptedCommandList` (`[7, 10]`)
doesn't list `moveToHueAndSaturation` (6); `identify` is missing because the endpoint has no Identify cluster. `actions`
follow `ActionKind`'s declaration order.
