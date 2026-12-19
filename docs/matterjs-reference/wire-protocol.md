# Wire protocol

[← matterjs-server reference](README.md)

## Connection

`ws://<host>:5580/ws` (`--port`, `--listen-address`). On connect the server immediately sends `server_info`
(`schema_version` 15, `min_supported_schema_version` 11). Events flow only after the client sends `start_listening`.

```mermaid
sequenceDiagram
    participant C as Client
    participant S as matterjs-server
    C->>S: WebSocket upgrade
    S-->>C: server_info {schema_version, min_supported_schema_version, sdk_version, fabric_id, …}
    C->>S: {"message_id":"1","command":"start_listening"}
    S-->>C: {"message_id":"1","result":[ …every node… ]}
    loop live
        S-->>C: {"event":"attribute_updated","data":[5,"1/6/0",true]}
        C->>S: {"message_id":"2","command":"device_command","args":{…}}
        S-->>C: {"message_id":"2","result":null}
    end
```

## Frames

```text
→ {"message_id":"42","command":"device_command","args":{…}}
← {"message_id":"42","result":…}
← {"message_id":"42","error_code":8,"details":"…","status":135,"cluster_status":null}
← {"event":"attribute_updated","data":[1,"1/6/0",true]}
```

- `message_id` is a string chosen by the client and echoed back.
- `args` may be omitted or `null`; non-object `args` → error 8 (`InvalidArguments`).
- `status` / `cluster_status` appear when the **device** answered with a Matter status. Commissioning errors also
  carry a `reason` (`not-discovered`, `passcode-mismatch`, `invalid-payload`, `attestation-rejected`, `timeout`).
- Frames carry no type field: a client tells them apart by their keys (`error_code`, `result`, `event`,
  `schema_version`).

## Node object

```json
{ "node_id": 1,
  "date_commissioned": "2026-…",
  "last_interview": "2026-…",
  "interview_version": 6,
  "available": true,
  "is_bridge": false,
  "endpoint_parents": {"1": 0},
  "attribute_subscriptions": [],
  "attributes": {
    "0/40/3": "Smart Relay",
    "1/6/0": true,
    "1/8/0": 128,
    "1/29/0": [{"0": 257, "1": 3}] } }
```

## Value encoding

| Matter type | Node data · events · `write_attribute` | `device_command` payload · command responses |
|---|---|---|
| struct | **tag-keyed**: `{"0":257,"1":3}` | **name-keyed**: `{"level":128}` (PascalCase accepted, camelized) |
| bitmap | number | number, or object `{"executeIfOff":true}` |
| enum | number | number |
| octet string | base64 | base64 |
| epoch-s / epoch-us | Unix time (the server converts from the Matter epoch) | Unix time |
| 64-bit ids / counters | unquoted JSON integers that can exceed 2^53: parse as u64/i64 | same |
| unknown / manufacturer cluster | decoded raw TLV: tag-keyed objects, base64 bytes, FeatureMap `{}` | same |

`command_name` is camelized: `"On"`, `"on"`, `"MoveToLevelWithOnOff"` are all valid. Attribute paths accept `*`
wildcards in `read_attribute`; `write_attribute` accepts `*` only as the endpoint.

## Global attributes (every cluster)

| ID | Hex | Name | Meaning |
|---:|---|---|---|
| 65528 | 0xFFF8 | `generatedCommandList` | Command ids the cluster can send (responses). |
| 65529 | 0xFFF9 | `acceptedCommandList` | **Commands you may invoke.** |
| 65531 | 0xFFFB | `attributeList` | Attribute ids present. |
| 65532 | 0xFFFC | `featureMap` | **Feature bitmap**: decides which optional items exist. |
| 65533 | 0xFFFD | `clusterRevision` | Revision of the cluster specification implemented. |

## Capability detection

```mermaid
flowchart LR
    a["ep/29/0<br/>DeviceTypeList<br/>what the endpoint is"] --> b["ep/29/1<br/>ServerList<br/>clusters present"]
    b --> c["ep/cl/65532<br/>FeatureMap<br/>optional features"]
    c --> d["ep/cl/65529<br/>AcceptedCommandList<br/>commands you may send"]
```

Build the model per endpoint from these, never from vendor or product names.
