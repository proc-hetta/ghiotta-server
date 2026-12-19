# Algorithms

[← Index](../README.md)

How the non-trivial parts work, with the diagrams that explain them.

| Page | Covers |
|---|---|
| [Matter connection](matter-connection.md) | Reconnect loop and backoff, handshake, request/response matching, connection epochs, ping-based dead-connection detection, frame parsing |
| [Change feed](change-feed.md) | Node cache, gapless snapshot + subscribe, the device hub's dirty set and 75 ms batching, the SSE stream, lag recovery, revocation |
| [Projection](projection.md) | From a Matter node to devices: endpoint discovery, kind selection, readiness, `online`, every state field |
| [Capabilities](capabilities.md) | Deciding which actions a device supports (`AcceptedCommandList` or attribute fallback) |
| [Unit conversions](unit-conversions.md) | Level ↔ %, mireds ↔ K, hue/saturation, CIE, °C, lux, battery, cover percentages, Matter durations |
| [Actions and presets](actions-and-presets.md) | Action → Matter command, clamping, freezing a device's state, applying a preset |
| [Commissioning and removal](commissioning-and-removal.md) | Pairing-code classification, BLE detection, naming, node removal and the external-removal watcher |
| [Error classification](../architecture/error-handling.md) | `MatterError` → `DeviceErrorKind` → HTTP status |

## End-to-end: a command and its echo

```mermaid
sequenceDiagram
    autonumber
    participant C as Client
    participant R as route
    participant DV as Devices
    participant MC as MatterClient
    participant CT as connection task
    participant M as matterjs-server
    participant NC as node cache
    participant H as hub task
    participant S as SSE stream

    C->>R: POST /devices/5:1/actions {"action":"on"}
    R->>DV: perform(5:1, On)
    DV->>MC: node(5) from the cache, supports(On)?
    DV->>MC: invoke(5, 1, On {})
    MC->>MC: register reply slot 42
    MC->>CT: Outgoing {epoch, 42, frame}
    CT->>M: {"message_id":"42","command":"device_command",…}
    M-->>CT: {"message_id":"42","result":null}
    CT->>MC: complete(42, Ok(null))
    MC-->>DV: Ok(())
    DV-->>R: Ok
    R-->>C: 202
    M-->>CT: {"event":"attribute_updated","data":[5,"1/6/0",true]}
    CT->>NC: apply (write lock), seq += 1, broadcast
    NC-->>H: NodeUpdate Event(AttributeUpdated)
    H->>H: dirty = {5}, deadline = now + 75 ms
    H->>H: flush: project node 5, compare, publish
    H-->>S: DeviceUpdate {seq, device 5:1 on = true}
    S-->>C: event: device
```
