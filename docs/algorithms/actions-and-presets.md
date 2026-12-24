# Actions and presets

[← Algorithms](README.md) · code: `src/devices/actions.rs`, `src/devices/mod.rs`, `src/models/preset.rs`,
`src/routes/presets.rs`

## Performing an action

```mermaid
sequenceDiagram
    autonumber
    participant R as route
    participant D as Devices::perform
    participant A as actions::perform
    participant MC as MatterClient

    R->>D: perform(id, action)
    D->>MC: node(id.node_id) from the cache
    alt no node, or the endpoint isn't a supported device
        D-->>R: NotFound (404)
    end
    alt bridge reports Reachable = false
        D-->>R: Unreachable (503)
    end
    D->>A: perform(matter, node, endpoint, action)
    A->>A: kind = ActionKind::from(action)
    alt not supports(node, endpoint, kind)
        A-->>R: Unsupported(kind) (422)
    end
    A->>A: check the value's domain, convert units,<br/>clamp to the device's range
    alt value outside its domain
        A-->>R: InvalidValue (422)
    end
    alt command
        A->>MC: invoke::#lt;C#gt;(node, endpoint, payload)
    else attribute
        A->>MC: write_attribute::#lt;A#gt;(node, endpoint, value)
        MC->>MC: first non-success path status → MatterError::Status
    end
    MC-->>R: Ok → 202, or MatterError → kind → status
```

The node comes from the cache, so the check is free; a device that the cache knows but that is offline is still sent
the command (matterjs-server answers `NodeNotReady` → 503 quickly, or the device times out → 504).

### Command construction

| Action | Payload | Why |
|---|---|---|
| `set_brightness` | `moveToLevelWithOnOff {level: at least MinLevel + 1, transitionTime: null, optionsMask: 0, optionsOverride: 0}` | `WithOnOff` switches the light on; `null` transition = `OnOffTransitionTime` (`set_fade`), else the device's default |
| `set_brightness_only` | `moveToLevel {…, optionsMask: EXECUTE_IF_OFF, optionsOverride: EXECUTE_IF_OFF}` | without ExecuteIfOff a light that is off would ignore it |
| colour commands | `…, transitionTime: 0, optionsMask: EXECUTE_IF_OFF, optionsOverride: EXECUTE_IF_OFF` | colour transition times aren't nullable; instant change; applies while off |
| colour commands, on a light with `set_color_loop` | `colorLoopSet {updateFlags: UPDATE_ACTION, action: 0, …}` first | some lights go on reporting the loop as active after a colour change; always sent, as a loop just started may not be in the cache yet |
| `set_color_loop` on | `moveToHueAndSaturation {hue: current, saturation: 254, …}` if the light isn't showing a hue, then `colorLoopSet {updateFlags: ACTION, DIRECTION, TIME, action: 2, direction: 1, time: 25, …}` | the loop only turns the hue; action 2 starts from the current one |
| `set_color_loop` off | `colorLoopSet {updateFlags: UPDATE_ACTION, action: 0, …}` | the light restores the hue from before |
| `on_for` | `onWithTimedOff {onOffControl: 0, onTime: seconds × 10, offWaitTime: 0}` | the device runs the timer |
| `identify` | `identify {identifyTime: seconds}` | whole seconds |
| `trigger_effect` | `triggerEffect {effectIdentifier, effectVariant: 0}` | |
| `set_position` / `set_tilt` | `goTo…Percentage {…Percent100thsValue: (100 − pct) × 100}` | Matter counts closed |
| `set_power_on_behavior` | write `StartUpOnOff` = 0/1/2 or `null` (`previous`) | |
| `set_fade` | write `OnOffTransitionTime` = `round(seconds × 10)`; `null` to `OnTransitionTime` and `OffTransitionTime` if they have a value | those two win over the common time |
| `set_mode` | write `SystemMode` (same numbers as `ThermostatMode`) | only a mode in `modes` |
| `set_*_setpoint` | write `round(°C × 100)`, then `max(min)` and `min(max)` | not `clamp`, which panics when a device reports min > max |
| `set_fan_mode` | write `FanMode` (same numbers as `FanMode`) | only a mode in `fan_modes` |

Field-less commands (`on`, `off`, `toggle`, `upOrOpen`…) are empty braced structs, so the payload is `{}` and not
`null`. Bitmaps are serialized as numbers, not as bitflags' flag names.

## Freezing a preset

`Devices::freeze(ids)` deduplicates and sorts the ids, then freezes each device's current `DeviceState`:

```mermaid
flowchart TD
    f(["freeze(device)"]) --> g{"exists?"}
    g -->|"no"| nf["NotFound (404)"]
    g -->|"yes"| on{"online?"}
    on -->|"no"| off["Offline (422): its state may be stale"]
    on -->|"yes"| k{"kind"}
    k -->|"light / relay, on"| l1["on: true, brightness (if > 0),<br/>colour: HS, XY or colour temperature"]
    k -->|"light / relay, off"| l0["on: false"]
    k -->|"cover"| cv["position, tilt (known ones)"]
    k -->|"thermostat / fan with on = false"| t0["on: false"]
    k -->|"thermostat"| th["on (if it has OnOff), mode,<br/>heating/cooling setpoint, fan_mode"]
    k -->|"fan"| fa["on (if it has OnOff), fan_mode"]
    k -->|"sensor"| nr["NotRestorable (422)"]
    l1 --> e{"state empty?"}
    l0 --> e
    cv --> e
    t0 --> e
    th --> e
    fa --> e
    e -->|"yes (e.g. cover without position,<br/>thermostat without mode)"| nr
    e -->|"no"| ok["PresetEntry {id, state}"]
```

A light in colour-temperature mode (or a CT-only light) saves `{mode: "temperature", kelvin}`.

## Applying a preset

```mermaid
flowchart LR
    p(["apply(preset)"]) --> j["join_all over the entries:<br/>every device at once"]
    j --> d1["device A: actions() in order,<br/>stop at the first error"]
    j --> d2["device B: …"]
    j --> d3["device C: …"]
    d1 --> r["results: [(id, Ok or DeviceError)]"]
    d2 --> r
    d3 --> r
    r --> resp["200 {results: [{id, error: null or {kind, message}}]}"]
```

`PresetState::actions()`:

```mermaid
flowchart TD
    s(["state"]) --> off{"on == false?"}
    off -->|"yes"| o["[off]"]
    off -->|"no"| seq["colour (set_color_temperature / _hs / _xy)<br/>→ level: set_brightness if brightness, else on (only if on is saved)<br/>→ set_position → set_tilt<br/>→ set_heating_setpoint → set_cooling_setpoint<br/>→ set_mode → set_fan_mode"]
```

- **Colour before level.** Colour commands carry ExecuteIfOff, so the light takes the colour while still off, and
  `set_brightness` then switches it on already right. The reverse order would flash the old colour.
- **Setpoints before the mode**, so a thermostat switched to `heat` doesn't start heating towards the old setpoint.
- Each action goes through `Devices::perform`, with the same support checks and clamping as the HTTP route: a device
  replaced by a different model since the preset was saved fails cleanly with `unsupported`.

## Consistency between the database and the hub

```mermaid
sequenceDiagram
    participant R1 as PATCH /presets/3 (A)
    participant R2 as PATCH /presets/3 (B)
    participant L as preset_writes mutex
    participant DB as PostgreSQL
    participant H as hub

    R1->>L: lock
    R2->>L: lock (waits)
    R1->>DB: transaction: SELECT … FOR UPDATE, update, replace entries
    R1->>DB: load_preset(3)
    R1->>H: set_preset(A's version), publish if changed
    R1->>L: unlock
    L-->>R2: acquired
    R2->>DB: transaction …
    R2->>H: set_preset(B's version)
    R2->>L: unlock
    Note over H: the hub ends with the last committed version,<br/>and events arrive in commit order
```

`forget_node` takes the same lock because it changes presets too. The design assumes one ghiotta-server instance per
database.
