# Presets

[← Features](README.md) · algorithm: [Actions and presets](../algorithms/actions-and-presets.md)

A preset is a named snapshot of the state of some devices ("Evening", "Movie", "Away"). Admins create it by
**freezing** the devices' current state; any authorized device can **apply** it, which sends every device back to
that state at once.

```mermaid
sequenceDiagram
    autonumber
    actor Admin
    actor User
    participant API as ghiotta-server
    participant DB as PostgreSQL
    participant Dev as Devices

    Admin->>API: POST /presets {"name":"Evening","devices":["5:1","7:1","9:1"]}
    API->>API: lock preset writes, freeze current states
    API->>DB: INSERT presets + preset_devices (jsonb)
    API->>API: hub.set_preset → SSE event: preset
    API-->>Admin: 201 Location: /api/v1/presets/3
    Note over User,Dev: later
    User->>API: POST /presets/3/apply
    par each device at once
        API->>Dev: 5:1 colour, then brightness
    and
        API->>Dev: 7:1 off
    and
        API->>Dev: 9:1 position, tilt
    end
    API-->>User: 200 {"results":[{"id":"5:1","error":null},…]}
```

## What is saved per kind

| Kind | Saved (`PresetState`) | Restored as (in order) |
|---|---|---|
| light, relay — on | `on: true`, `brightness`, `color` (HS, XY, or colour temperature) | colour → `set_brightness` (or `on` without a level) |
| light, relay — off | `on: false` | `off` |
| cover | `position`, `tilt` | `set_position` → `set_tilt` |
| thermostat | `mode`, `heating_setpoint`, `cooling_setpoint`, `fan_mode`, and `on` if it has OnOff | `on` (if saved) → setpoints → `set_mode` → `set_fan_mode` |
| thermostat with OnOff — off | `on: false` | `off` |
| fan | `fan_mode`, and `on` if it has OnOff | `on` → `set_fan_mode` |
| fan with OnOff — off | `on: false` | `off` |
| sensor | — | freezing it is **422** (`NotRestorable`) |

Order matters: a light accepts colour while off (ExecuteIfOff) and `set_brightness` switches it on, so colour goes
first and the light comes on already in the right colour. A thermostat's setpoints go before its mode.

A colour loop isn't saved: the preset keeps the colour the light had at that moment, and applying it stops the loop.

## Rules

| Rule | Result |
|---|---|
| `devices` lists an unknown device | 404 |
| a device is offline (its state may be stale) | 422 |
| a device is a sensor, or a cover that doesn't know its position | 422 |
| name taken | 409 |
| duplicate ids in `devices` | deduplicated; entries are sorted by device id |
| `PATCH` with `devices` | freezes those devices again and replaces every saved entry |
| `PATCH` with only `name` | renames, keeps the entries |
| apply: some devices fail | still **200**; each failure in `results[].error = {kind, message}` |
| a node is removed | its entries are deleted from every preset; presets left empty are deleted (`preset_removed`) |

`error.kind` is a `DeviceErrorKind`: `not_found`, `offline`, `unsupported`, `invalid_value`, `busy`, `timeout`,
`failed`. No HTTP statuses inside a 200 body. A device's actions stop at its first failure; other devices continue.

## Example

```json
{
  "id": 3,
  "name": "Evening",
  "devices": [
    {"id": "5:1", "state": {"on": true, "brightness": 40, "color": {"mode": "temperature", "kelvin": 2700}}},
    {"id": "7:1", "state": {"on": false}},
    {"id": "9:1", "state": {"position": 20, "tilt": 50}},
    {"id": "3:1", "state": {"mode": "heat", "heating_setpoint": 21.0, "cooling_setpoint": 26.0}}
  ]
}
```

Presets are kept in the hub as well as the database, so `GET /presets` and the event stream's `snapshot.presets`
never hit the database, and preset events share the stream's `seq`.
