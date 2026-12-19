# HTTP API reference

[← Features](README.md)

Base path `/api/v1`. Every route needs `Authorization: Bearer <token>`. Bodies are JSON
(`Content-Type: application/json`); errors are `application/problem+json` (see
[Error handling](../architecture/error-handling.md)). The authoritative, machine-readable description is the
OpenAPI 3.1 document at `/openapi.json` when the server is built with `--features openapi`.

Legend: 🔑 any authorized device · 🛡️ admin only.

## Endpoints

| Method | Path | Auth | Success | Errors | Operation id |
|---|---|---|---|---|---|
| GET | `/devices` | 🔑 | 200 `DeviceState[]` sorted by id | | `get_devices` |
| GET | `/devices/{id}` | 🔑 | 200 `DeviceState` | 400 malformed id, 404 | `get_device` |
| POST | `/devices/{id}/actions` | 🔑 | **202**, no body | 400, 404, 422 unsupported / invalid value / offline, 502, 503, 504 | `perform_device_action` |
| PUT | `/devices/{id}/name` | 🛡️ | 200 `DeviceState` | 400, 404, 409 name taken | `rename_device` |
| GET | `/devices/events` | 🔑 | 200 `text/event-stream` of `DeviceEvent` | 503 hub stopped | `get_device_events` |
| GET | `/presets` | 🔑 | 200 `Preset[]` | | `get_presets` |
| GET | `/presets/{id}` | 🔑 | 200 `Preset` | 400, 404 | `get_preset` |
| POST | `/presets` | 🛡️ | **201** `Preset` + `Location` | 400, 404 device, 409 name, 422 offline / sensor | `create` |
| PATCH | `/presets/{id}` | 🛡️ | 200 `Preset` | 400, 404, 409, 422 | `change` |
| DELETE | `/presets/{id}` | 🛡️ | 204 | 400, 404 | `delete` |
| POST | `/presets/{id}/apply` | 🔑 | 200 `{results: [{id, error}]}` | 400, 404 | `apply` |
| GET | `/matter/status` | 🛡️ | 200 `MatterStatus` | | `get_matter_status` |
| POST | `/matter/commission` | 🛡️ | **201** `{node_id, devices, name_conflict}` | 400, 404 not discovered, 422, 502, 503, 504 | `commission` |
| DELETE | `/matter/nodes/{node_id}` | 🛡️ | 204 | 400, 404, 502, 503, 504 | `remove_node` |
| GET | `/authorized-devices` | 🛡️ | 200 `AuthorizedDevice[]` | | `get_authorized_devices` |
| POST | `/authorized-devices` | 🛡️ | **201** `AuthorizedDevice` + `Location` | 400, 409 name or token taken | `create_authorized_device` |
| GET | `/authorized-devices/{id}` | 🛡️ | 200 `AuthorizedDevice` | 400, 404 | `get_authorized_device` |
| PATCH | `/authorized-devices/{id}` | 🛡️ | 200 `AuthorizedDevice` | 400, 404, 409, 422 last admin | `update_authorized_device` |
| DELETE | `/authorized-devices/{id}` | 🛡️ | 204 | 400, 404, 422 last admin | `delete_authorized_device` |
| GET | `/authorized-devices/self` | 🔑 | 200 `AuthorizedDevice` | | `get_self_authorized_device` |

Every route can also answer 401 (missing, unknown or disabled token), 403 (admin route, non-admin token), and the
database statuses 502/503/500.

Outside `/api/v1`, with the `openapi` feature only: `GET /openapi.json`, `GET /swagger`.

## Request bodies

| Endpoint | Body | Validation |
|---|---|---|
| `POST /devices/{id}/actions` | `Action`, tagged by `action` (see [Actions](actions.md)) | per action: ranges, device support |
| `PUT /devices/{id}/name` | `{"name": "Kitchen"}` | 1–64 chars |
| `POST /presets` | `{"name": "Evening", "devices": ["5:1", "7:1"]}` | name 1–64, at least one device |
| `PATCH /presets/{id}` | `{"name"?: "…", "devices"?: ["…"]}` | same rules for the fields given |
| `POST /matter/commission` | `{"code", "name"?, "wifi"?: {"ssid", "password"}, "thread_dataset"?, "ip_address"?}` | name 1–60, ssid 1–32, dataset ≥ 2 hex chars |
| `POST /authorized-devices` | `{"name", "admin", "token"}` | name 5–30, token a UUID |
| `PATCH /authorized-devices/{id}` | `{"name"?, "admin"?, "enabled"?}` | name 5–30 |

## Identifiers

| Id | Format | Example |
|---|---|---|
| Device | `node:endpoint`, decimal; pattern `^[0-9]+:[0-9]+$` | `5:1` |
| Node | unsigned 64-bit decimal | `5` |
| Preset | `i32` | `3` |
| Authorized device | `i32` | `1` |

## Example session

```http
POST /api/v1/devices/5:1/actions HTTP/1.1
Authorization: Bearer 6f1c2a7e-3b4d-4c8e-9a1f-2d3e4f5a6b7c
Content-Type: application/json

{"action": "set_color_temperature", "kelvin": 2700}
```

```http
HTTP/1.1 202 Accepted
```

The new state then arrives on the event stream (and in `GET /devices/5:1`) once the device reports it:

```text
event: device
id: 1043
data: {"seq":1043,"device":{"id":"5:1","name":"Kitchen","kind":"light","online":true,"on":true,"brightness":60,"color_temperature":{"kelvin":2703,"min_kelvin":2000,"max_kelvin":6535},"color":{"mode":"temperature"},"actions":["on","off","toggle","set_brightness","set_brightness_only","set_color_temperature","identify"]}}
```

## Status code summary

```mermaid
flowchart LR
    subgraph ok["2xx"]
        s200["200 read / update"]
        s201["201 created (+ Location)"]
        s202["202 action accepted by the device"]
        s204["204 deleted"]
    end
    subgraph client["4xx · detail set"]
        s400["400 malformed input / validation"]
        s401["401 token"]
        s403["403 not admin"]
        s404["404 unknown"]
        s409["409 name/token taken"]
        s415["415 content type"]
        s422["422 refused value or state"]
    end
    subgraph server["5xx · no detail"]
        s500["500 our bug"]
        s502["502 Matter / DB failed"]
        s503["503 offline / busy / pool exhausted / hub stopped"]
        s504["504 timeout"]
    end
```
