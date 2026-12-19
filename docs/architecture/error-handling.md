# Error handling

[← Architecture](README.md)

Every error response is an RFC 9457 `application/problem+json` body:

```json
{ "status": 422, "title": "Unprocessable Entity",
  "detail": "the device doesn't support SetColorHs" }
```

`detail` is set **only for client errors** (4xx). Server errors (5xx) carry no detail; the cause goes to the log.

## Error types

```mermaid
classDiagram
    class ApiError {
        Status(StatusCode)
        Diesel(diesel Error)
        Pool(PoolError)
        Matter(MatterError)
        Device(DeviceError)
        InvalidRequest(String)
    }
    class DeviceError {
        NotFound(DeviceId)
        PresetNotFound(i32)
        Offline(DeviceId)
        Unreachable(DeviceId)
        Unsupported(ActionKind)
        InvalidValue(String)
        NotRestorable(DeviceId)
        Unavailable
        Matter(MatterError)
        +kind() DeviceErrorKind
    }
    class MatterError {
        Disconnected
        Timeout
        Server(code, details, status, cluster_status, reason)
        Status(status, cluster_status)
        Protocol(serde_json Error)
    }
    class DeviceErrorKind {
        <<enumeration>>
        not_found
        offline
        unsupported
        invalid_value
        busy
        timeout
        failed
    }
    ApiError --> DeviceError
    ApiError --> MatterError
    DeviceError --> MatterError
    DeviceError ..> DeviceErrorKind : kind()
    MatterError ..> DeviceErrorKind : From
```

- `MatterError::Server` is an error frame from matterjs-server (`error_code`, optional device `status`, optional
  commissioning `reason`).
- `MatterError::Status` is a request that succeeded but whose result carries a non-success device status (a
  `write_attribute` path).
- `DeviceErrorKind` is the **one** classification of Matter failures. HTTP statuses derive from it, and
  `POST /presets/{id}/apply` reports it per device, so the two can't drift apart.

## Classifying a Matter failure

```mermaid
flowchart TD
    e["MatterError"] --> d{"variant"}
    d -->|"Disconnected"| off["offline"]
    d -->|"Timeout"| to["timeout"]
    d -->|"Protocol"| fail["failed"]
    d -->|"Status { status }"| st1{"by_status(status)"}
    st1 -->|"match"| kindA["that kind"]
    st1 -->|"no match"| fail
    d -->|"Server { code, status, reason }"| st2{"device status<br/>present and known?"}
    st2 -->|"yes"| kindB["by_status"]
    st2 -->|"no"| rs{"commissioning<br/>reason?"}
    rs -->|"yes"| kindC["by_reason"]
    rs -->|"no"| kindD["by_code"]
```

| Source | Value | Kind |
|---|---|---|
| device status | `UNSUPPORTED_COMMAND` 0x81, `UNSUPPORTED_CLUSTER` 0xC3, `UNSUPPORTED_ENDPOINT` 0x7F | `unsupported` |
| device status | `CONSTRAINT_ERROR` 0x87 | `invalid_value` |
| device status | `BUSY` 0x9C | `busy` |
| device status | `TIMEOUT` 0x94 | `timeout` |
| commissioning reason | `not-discovered` | `not_found` |
| commissioning reason | `passcode-mismatch`, `invalid-payload`, `attestation-rejected` | `invalid_value` |
| commissioning reason | `timeout` | `timeout` |
| server `error_code` | `NodeNotReady` 3, `NodeNotResolving` 4 | `offline` |
| server `error_code` | `NodeNotExists` 5 | `not_found` |
| anything else | | `failed` |

## From error to HTTP status

```mermaid
flowchart TD
    a["ApiError"] --> v{"variant"}
    v -->|"Status(s)"| s["s (401, 403…)"]
    v -->|"Diesel NotFound"| n404["404"]
    v -->|"Diesel unique violation"| n409["409<br/>detail: already in use by another entry"]
    v -->|"Diesel, database failure<br/>(SQLSTATE 08, 53, 57, 58, XX,<br/>closed connection)"| n502a["502"]
    v -->|"Diesel, other"| n500a["500"]
    v -->|"Pool"| pool{"PoolError"}
    pool -->|"wait timeout (all busy)"| n503a["503"]
    pool -->|"create / recycle timeout, backend"| n502b["502"]
    pool -->|"closed, no runtime, post_create hook"| n500b["500"]
    v -->|"InvalidRequest"| n422a["422"]
    v -->|"Device"| dv{"DeviceError"}
    dv -->|"NotFound, PresetNotFound"| n404b["404"]
    dv -->|"Unsupported, InvalidValue,<br/>NotRestorable, Offline"| n422b["422"]
    dv -->|"Unavailable, Unreachable"| n503b["503"]
    dv -->|"Matter(e)"| me
    v -->|"Matter(e)"| me{"our bug?<br/>Protocol, or InvalidArguments /<br/>InvalidCommand without reason,<br/>and kind = failed"}
    me -->|"yes"| n500c["500"]
    me -->|"no"| k{"kind"}
    k -->|"not_found"| k404["404"]
    k -->|"offline, busy"| k503["503"]
    k -->|"unsupported, invalid_value"| k422["422"]
    k -->|"timeout"| k504["504"]
    k -->|"failed"| k502["502"]
```

`DeviceError::Offline` is 422 (a preset can't freeze a device whose state may be stale) while
`DeviceError::Unreachable` and a disconnected matterjs-server are 503 (try again later).

## Errors that don't come from handlers

`problem_for_plain_errors` (innermost `map_response` layer) turns every other error response into problem+json:

| Cause | Status | `detail` |
|---|---|---|
| Malformed JSON | 400 | axum's message |
| JSON that doesn't match the type (missing field, unknown `action`) | 422 | axum's message |
| Missing `Content-Type: application/json` | 415 | axum's message |
| Malformed path parameter (e.g. device id `abc`) | 400 | axum's message |
| `validator` rule failed (`Valid<Json<…>>`: lengths, non-empty lists) | 400 | the validation errors |
| Unknown route | 404 | none |
| Wrong method | 405 | none; `Allow` header kept |
| Handler panic | 500 | none (`CatchPanicLayer`; the panic message is logged) |

A 4xx keeps its plain-text message as `detail`; a 5xx's message is only logged. Responses that are already
problem+json pass through untouched.

## Logging

`ApiError::into_response` logs client errors at `WARN` and server errors at `ERROR`, with the full error chain.
A 401 also sets `WWW-Authenticate: Bearer`.

## OpenAPI documentation of errors

Every operation documents a problem+json `default` response, its token's 401 (and 403 for admin routes), and its own
statuses through named groups in the route's `transform`:

| Group | Statuses | Used for |
|---|---|---|
| `BY_ID` | 400, 404 | a path id: malformed or unknown |
| `BODY` | 400, 422 | a JSON body: malformed or invalid |
| `TAKEN` | 409 | a name or token another entry has |
| `REFUSED` | 422 | refused after parsing (e.g. last admin) |
| `MATTER` | 502, 503, 504 | a call to matterjs-server or the device |
| `HUB_STOPPED` | 503 | the device hub has stopped |
| `NOT_DISCOVERED` | 404 | commissioning: no device answered |
