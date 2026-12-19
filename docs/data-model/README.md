# Data model

[← Index](../README.md)

| Page | Covers |
|---|---|
| [Database](database.md) | PostgreSQL schema (ER diagram), columns and constraints, migrations history, Rust row types |
| [API types](api-types.md) | Everything the HTTP API sends and receives: `DeviceState`, `Action`, `Preset`, events, status, errors |
| [Matter types](matter-types.md) | ghiotta-server's internal model of matterjs-server data: nodes, attribute paths, events, typed clusters |

Where each kind of data lives:

```mermaid
flowchart LR
    subgraph pg["PostgreSQL (durable)"]
        ad["authorized_devices"]
        sd["smart_devices (names)"]
        pr["presets + preset_devices"]
    end
    subgraph mem["ghiotta-server memory (rebuilt at start)"]
        nc["node cache<br/>(from matterjs-server)"]
        hub["hub: devices, names, presets"]
    end
    subgraph mjs["matterjs-server storage"]
        nodes["commissioned nodes, fabric,<br/>Wi-Fi / Thread credentials"]
    end
    nodes -->|"start_listening + events"| nc
    nc -->|"projection"| hub
    sd -->|"load at startup"| hub
    pr -->|"load at startup"| hub
    ad -->|"every request (token lookup)"| auth["TokenSession"]
```

- **matterjs-server owns the devices.** ghiotta-server never stores Matter state; after a restart it gets everything
  again from `start_listening`.
- **PostgreSQL owns what Matter doesn't have:** names, presets and API access.
- **The hub mirrors names and presets** so reads and the event stream never touch the database.
