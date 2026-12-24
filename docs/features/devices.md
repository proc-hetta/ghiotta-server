# Devices

[← Features](README.md) · algorithm: [Projection](../algorithms/projection.md)

A **device** is one Matter **endpoint** of a supported kind. A 4-channel relay is one node and four devices (`5:1` …
`5:4`); a colour bulb is one node and one device (`7:1`). The server keeps every device current from the Matter
node cache and serves it from memory: `GET /devices` never contacts a device.

```mermaid
flowchart LR
    node["Matter node 5<br/>(one commissioned product)"] --> ep0["endpoint 0<br/>RootNode: skipped"]
    node --> ep1["endpoint 1<br/>OnOffPlugInUnit"]
    node --> ep2["endpoint 2<br/>OnOffPlugInUnit"]
    node --> ep3["endpoint 3<br/>ElectricalSensor: skipped"]
    ep1 --> d1["device 5:1<br/>kind relay"]
    ep2 --> d2["device 5:2<br/>kind relay"]
```

## Kinds

The Descriptor `DeviceTypeList` of the endpoint decides **only** the kind, and whether the endpoint is a device at
all. When an endpoint lists several supported types, the first kind in this table's order wins.

| `kind` | Matter device types (id) | Main attribute (device skipped until it reports it) |
|---|---|---|
| `light` | OnOffLight (0x0100), DimmableLight (0x0101), ColorTemperatureLight (0x010C), ExtendedColorLight (0x010D) | OnOff `OnOff` |
| `relay` | OnOffPlugInUnit (0x010A), DimmablePlugInUnit (0x010B), MountedOnOffControl (0x010F), MountedDimmableLoadControl (0x0110) | OnOff `OnOff` |
| `cover` | WindowCovering (0x0202) | WindowCovering `OperationalStatus` |
| `thermostat` | Thermostat (0x0301), RoomAirConditioner (0x0072) | Thermostat `SystemMode` |
| `fan` | Fan (0x002B) | FanControl `FanMode` |
| `sensor` | ContactSensor (0x0015), WaterLeakDetector (0x0043), LightSensor (0x0106), OccupancySensor (0x0107), TemperatureSensor (0x0302), PressureSensor (0x0305), HumiditySensor (0x0307) | any sensor field |

RootNode, Aggregator, BridgedNode, ElectricalSensor and every other type are not devices.

## State

`DeviceState` is **flat** and **complete**. Optional fields follow what the endpoint actually reports, not what its
device type promises (devices don't always match their declared type):

- a field is **absent** when the device doesn't have it;
- it is **`null`** when the device has it but reports no value right now (e.g. a sensor before its first reading).

| Field | Present when the endpoint reports | API unit / conversion |
|---|---|---|
| `id` | always | `"node:endpoint"` |
| `name` | always (`null` until named) | 1–64 chars, unique |
| `kind` | always | see above |
| `subtype` | there is something to add to `kind` | `plug`, `mounted`, `air_conditioner` (see [below](#subtypes)) |
| `online` | always | matterjs-server connected **and** node `available` **and** bridge `Reachable` |
| `on` | OnOff `OnOff` | bool |
| `power_on_behavior` | OnOff `StartUpOnOff` | `off`, `on`, `toggle`, `previous` (Matter's `null`); `null` for an unknown value |
| `fade_seconds` | LevelControl `OnOffTransitionTime` | seconds, to the tenth |
| `brightness` | LevelControl `CurrentLevel` | 1–100 %, between `MinLevel` and `MaxLevel` |
| `color_temperature` | `ColorTemperatureMireds` + physical min/max | `{kelvin, min_kelvin, max_kelvin}` |
| `color` | `CurrentHue` or `CurrentX`; shape by `ColorMode` | `{mode: "hs", hue°, saturation%}`, `{mode: "xy", x, y}` or `{mode: "temperature"}` |
| `color_loop` | ColorControl `ColorLoopActive` | bool: the light is cycling through the hues, and `color` follows it |
| `temperature` | TemperatureMeasurement `MeasuredValue`, else Thermostat `LocalTemperature` | °C |
| `humidity` | RelativeHumidityMeasurement `MeasuredValue` | % |
| `pressure` | PressureMeasurement `MeasuredValue` | hPa |
| `illuminance` | IlluminanceMeasurement `MeasuredValue` | lux |
| `occupied` | OccupancySensing `Occupancy` | bit 0 |
| `contact` | BooleanState `StateValue` on a ContactSensor | `true` = closed |
| `leak` | BooleanState `StateValue` on a WaterLeakDetector | `true` = water detected |
| `battery` | PowerSource `BatPercentRemaining`, on the endpoint or else on endpoint 0 | % |
| `position`, `target_position`, `tilt` | WindowCovering lift/tilt `…Percent100ths` | % **open** |
| `moving` | WindowCovering `OperationalStatus` | global bits ≠ stopped |
| `mode` | Thermostat `SystemMode` | `off`, `auto`, `cool`, `heat`, `emergency_heat`, `precooling`, `fan_only`, `dry`, `sleep` |
| `modes` | Thermostat `SystemMode` | modes `set_mode` accepts (see below) |
| `heating_setpoint`, `cooling_setpoint` | `OccupiedHeating/CoolingSetpoint` | `{celsius, min, max}` |
| `running` | Thermostat `ThermostatRunningState` | `heating`, `cooling`, `fan`, `idle` |
| `fan_mode` | FanControl `FanMode` | `off`, `low`, `medium`, `high`, `on`, `auto`, `smart` |
| `fan_modes` | FanControl `FanMode` | modes `set_fan_mode` accepts, by `FanModeSequence` |
| `actions` | always | the `ActionKind`s `POST /devices/{id}/actions` accepts |

Examples:

```json
{"id":"5:1","name":"Kitchen","kind":"light","online":true,"on":true,"power_on_behavior":"previous",
 "brightness":60,"color_temperature":{"kelvin":2703,"min_kelvin":2000,"max_kelvin":6535},
 "color":{"mode":"temperature"},
 "actions":["on","off","toggle","on_for","set_power_on_behavior","set_brightness","set_brightness_only",
            "set_color_temperature","set_color_hs","set_color_xy","identify","trigger_effect"]}

{"id":"9:1","name":"Bedroom blinds","kind":"cover","online":true,"position":30,"target_position":30,
 "tilt":null,"moving":false,"actions":["identify","open","close","stop","set_position","set_tilt"]}

{"id":"3:1","name":"Living room","kind":"thermostat","online":true,"temperature":20.5,"mode":"heat",
 "modes":["off","heat","cool","auto"],"heating_setpoint":{"celsius":21.0,"min":7.0,"max":30.0},
 "cooling_setpoint":{"celsius":26.0,"min":16.0,"max":32.0},"running":"heating",
 "actions":["set_mode","set_heating_setpoint","set_cooling_setpoint"]}

{"id":"12:1","name":"Hall sensor","kind":"sensor","online":true,"temperature":19.84,"humidity":48.2,
 "battery":85,"actions":["identify"]}
```

### Subtypes

`subtype` tells apart things of the same `kind`, mostly to show the right icon. It is absent when `kind` says it all or
the difference can't be known.

| `subtype` | `kind` | When the endpoint lists |
|---|---|---|
| `mounted` | `relay` | MountedOnOffControl or MountedDimmableLoadControl, alone or next to a plug type |
| `plug` | `relay` | only OnOffPlugInUnit revision ≥ 4 or DimmablePlugInUnit revision ≥ 5 |
| *absent* | `relay` | only a plug type of an earlier revision: a plug **or** a mounted relay |
| `air_conditioner` | `thermostat` | RoomAirConditioner |

The rules for relays are the heuristic of the Matter 1.4.2 Device Library (§ 5.1 and § 5.2): mounted relays had no
device type of their own before Matter 1.4 and declared themselves as plugs.

### Fading

`fade_seconds` is how long `on`, `off`, `toggle` and brightness changes take to fade, on devices that let it be set
(`set_fade`). A device may also have `OnTransitionTime` and `OffTransitionTime`, which win over it when switching on or
off; they aren't shown, so `fade_seconds` may differ from the real on/off fade until `set_fade` clears them. The
device does the fading and goes back to the brightness it had: see
[Smooth on and off](actions.md#smooth-on-and-off). The attribute isn't non-volatile in the specification, so a device
may go back to its default after a power cut.

### Thermostat modes

`modes` always contains `off`, plus `heat` and/or `cool` by `ControlSequenceOfOperation` (or, if that is unknown, by
which setpoints the thermostat has), plus `auto` when it has both and `MinSetpointDeadBand` (the AutoMode feature).

### Fans and air conditioners

A **RoomAirConditioner** is a `thermostat` that also has OnOff (so `on` and the on/off actions) and a FanControl
*server* on the same endpoint (so `fan_mode`, `fan_modes`, `set_fan_mode`). On the plain Thermostat device type
FanControl is a *client* cluster (the thermostat drives a separate fan), so it has no fan fields. A standalone Fan
(0x002B) is kind `fan`.

`fan_modes` by `FanModeSequence`: `OffLowMedHigh` → off/low/medium/high; `OffLowHigh` → off/low/high;
`…Auto` variants add `auto`; `OffHigh` or unknown → off/high (both mandatory).

### Online and bridges

```mermaid
flowchart LR
    c{"matterjs-server<br/>connected?"} -->|"no"| off["online = false"]
    c -->|"yes"| a{"node.available?"}
    a -->|"no"| off
    a -->|"yes"| r{"BridgedDeviceBasicInformation<br/>Reachable on the endpoint,<br/>or on the endpoint whose<br/>PartsList contains it?"}
    r -->|"false"| off
    r -->|"true, or no such cluster"| on["online = true"]
```

While disconnected from matterjs-server the last known state is kept and every device shows `online: false`.

## Names

Names belong to devices (endpoints), are 1–64 characters and unique across all devices (`UNIQUE` in
`smart_devices`). They are stored in PostgreSQL, loaded into the hub at startup and applied to every projection.

| How | Rules |
|---|---|
| `PUT /devices/{id}/name` (admin) | 404 for an unknown device, 409 if another device has the name; returns the updated state and publishes it on the event stream |
| `name` when commissioning | one device: the name as is; several: `name 1`, `name 2`, … in endpoint order (max 60 chars to leave room) |
| node removal | the node's names are deleted |

A device that has never been named has `name: null`. Unchanged or refused renames publish nothing.
