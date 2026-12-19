# Commissioning and removal

[← Algorithms](README.md) · code: `src/matter/commissioning.rs`, `src/routes/matter.rs`, `src/node_removal.rs`,
`src/db/device_names.rs`

## Classifying the pairing code

```mermaid
flowchart TD
    c(["code"]) --> trim["trim"]
    trim --> mt{"starts with MT: ?"}
    mt -->|"yes"| qr["Qr(code)"]
    mt -->|"no"| strip["remove dashes and spaces"]
    strip --> dig{"only digits?"}
    dig -->|"no"| none["None → 422"]
    dig -->|"yes"| len{"length"}
    len -->|"11 or 21"| man["Manual(digits)"]
    len -->|"8"| pin{"forbidden PIN?<br/>00000000, 11111111 … 99999999,<br/>12345678, 87654321"}
    pin -->|"yes"| none
    pin -->|"no"| sp["SetupPin(n)"]
    len -->|"other"| none
```

## Commissioning sequence

```mermaid
sequenceDiagram
    autonumber
    participant A as Admin
    participant R as POST /matter/commission
    participant MC as MatterClient
    participant M as matterjs-server
    participant D as Device
    participant H as Devices (hub)
    participant DB as PostgreSQL

    A->>R: {code, name?, wifi?, thread_dataset?, ip_address?}
    R->>R: PairingCode::parse, ip_address only with a PIN
    opt wifi
        R->>MC: set_wifi_credentials {ssid, credentials}
    end
    opt thread_dataset
        R->>MC: set_thread_dataset {dataset}
    end
    alt QR
        R->>MC: parse_onboarding_payload {code}
        MC-->>R: payloads[].discovery_capabilities
        R->>MC: commission_with_code {code, network_only: no payload has BLE}
    else manual code
        R->>MC: commission_with_code {code, network_only: false}
    else setup PIN
        R->>MC: commission_on_network {setup_pin_code, ip_addr?}
    end
    Note over MC,M: discovery_timeout_s = commission timeout<br/>request timeout = that + 60 s
    M->>D: discover (BLE and/or DNS-SD), PASE, attestation,<br/>network credentials, CASE, interview
    M-->>H: event node_added (hub shows the devices, unnamed)
    M-->>MC: result: MatterNode
    MC-->>R: node
    R->>H: devices_of(node): project now
    opt name
        R->>R: names: "name" or "name 1", "name 2"… in endpoint order
        R->>DB: pool.get(), upsert names
        alt saved
            R->>H: set_names → device events with the names
        else unique violation
            R->>R: name_conflict = true
        else other error
            R->>R: log a warning
        end
    end
    R-->>A: 201 {node_id, devices, name_conflict}
```

- **BLE only when useful.** For a QR code, `parse_onboarding_payload` runs locally on matterjs-server (no device
  contacted). If no payload advertises BLE (bit 1 of `discovery_capabilities`), `network_only: true` avoids a useless
  BLE scan. A manual code doesn't say, so both are tried.
- **No check-then-insert for names.** Names depend on endpoints, known only after commissioning; the `UNIQUE`
  constraint is the only check, so two concurrent commissionings can't both take a name.
- **The database is touched last.** Commissioning can take minutes; the connection is taken from the pool only after
  it, so slow commissionings don't hold pool slots.

## Removal

```mermaid
sequenceDiagram
    autonumber
    participant A as Admin
    participant R as DELETE /matter/nodes/{id}
    participant M as matterjs-server
    participant F as forget_node
    participant L as preset_writes
    participant DB as PostgreSQL
    participant H as hub
    participant W as removal watcher

    A->>R: DELETE /matter/nodes/12
    R->>M: remove_node {node_id: 12}
    alt success
        M-->>R: ok
        M-->>W: event node_removed 12
    else NodeNotExists
        M-->>R: error 5 (remembered)
    else other error
        R-->>A: 502 / 503 / 504
    end
    R->>F: forget_node(12)
    F->>L: lock
    F->>DB: transaction: delete names of 12,<br/>delete preset entries of 12 (RETURNING preset ids),<br/>delete those presets now empty
    F->>H: forget_node: drop names, publish preset / preset_removed
    F->>L: unlock
    F-->>R: rows deleted
    alt NodeNotExists and 0 rows
        R-->>A: 404
    else
        R-->>A: 204
    end
    W->>F: forget_node(12) again
    F-->>W: 0 rows (idempotent)
```

The node's devices disappear from the hub through the node cache (`node_removed` → dirty → `removed` events), not
through `forget_node`.

## External-removal watcher

```mermaid
flowchart TD
    s(["forget_removed_nodes"]) --> sub["subscribe to node updates"]
    sub --> c0{"already connected?"}
    c0 -->|"yes"| warn0["warn_unknown_nodes"]
    c0 -->|"no"| loop
    warn0 --> loop{"next update"}
    loop -->|"Event node_removed(n)"| fn["forget_node(n)<br/>log if it deleted something,<br/>warn on failure"]
    loop -->|"Resynced"| wu["warn_unknown_nodes"]
    loop -->|"Lagged"| wu
    loop -->|"other event"| loop
    loop -->|"shutdown or Closed"| e(["return"])
    fn --> loop
    wu --> loop
```

`warn_unknown_nodes` compares the nodes with names or preset entries (`Devices::remembered_nodes`) with the nodes
matterjs-server knows, and **only logs** the difference. Deleting automatically would erase every name and preset the
first time ghiotta-server connects to a matterjs-server with empty or different storage.
