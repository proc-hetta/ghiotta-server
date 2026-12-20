# ghiotta-server — technical documentation

ghiotta-server is a Rust HTTP API that sits in front of **matterjs-server 1.6.1**. It hides Matter (and
Matter-over-Thread) details behind a small domain model (lights, relays, covers, thermostats, fans, sensors) and adds
features Matter doesn't have: names, presets, a deduplicated real-time change feed, and token-based access for the
devices (phones, wall panels) that use it.

```mermaid
flowchart LR
    subgraph clients["Clients"]
        app["Mobile app / wall panel<br/>(authorized device)"]
        admin["Admin app<br/>(authorized device, admin)"]
    end
    subgraph host["Server host"]
        gs["<b>ghiotta-server</b><br/>Rust · axum · tokio<br/>:8000 /api/v1"]
        avahi["Avahi<br/>mDNS"]
        pg[("PostgreSQL<br/>names, presets,<br/>authorized devices")]
        mjs["<b>matterjs-server</b> 1.6.1<br/>Matter controller<br/>ws://…:5580/ws"]
    end
    subgraph matter["Matter fabric"]
        wifi["Wi-Fi / Ethernet devices"]
        br["Thread border router"]
        thread["Thread devices"]
    end
    app -->|"HTTPS + Bearer token<br/>REST + SSE"| gs
    admin -->|"HTTPS + Bearer token"| gs
    gs -->|"D-Bus: publish _ghiotta._tcp"| avahi
    avahi -.->|"discovery on the LAN"| app
    gs -->|"Diesel async<br/>deadpool"| pg
    gs <-->|"one WebSocket<br/>JSON frames"| mjs
    mjs <-->|"Matter over IP"| wifi
    mjs <-->|"Matter over IP"| br
    br <-->|"802.15.4"| thread
```

## Contents

| Section | What you'll find |
|---|---|
| [Getting started](getting-started.md) | Requirements, configuration, running locally and in Docker, first admin token |
| [Architecture](architecture/README.md) | Layers, modules, runtime (tasks, channels, locks), startup and shutdown, errors, security |
| [Features](features/README.md) | What the server does, feature by feature, and the full [HTTP API](features/http-api.md) |
| [Algorithms](algorithms/README.md) | How it works inside: sequence, flow and state diagrams for every non-trivial mechanism |
| [Data model](data-model/README.md) | Database schema and migrations, API types, internal Matter types |
| [matterjs-server reference](matterjs-reference/README.md) | The matterjs-server WebSocket protocol, device types and the 30 most common clusters |
| [Gotchas](gotchas.md) | Traps in Matter, matterjs-server, the API, the database and the tooling |
| [Design decisions](decisions.md) | Choices made, with the reasons and the alternatives rejected |
| [Operations & troubleshooting](operations.md) | Logs, proxies, monitoring, common failures and what they mean |
| [Development](development.md) | Workflow, conventions, checks before a commit, testing against virtual devices |
| [Glossary](glossary.md) | Matter and project terms |

`docs/architecture.md` is the original design document and rollout log; the pages above describe the code as it is.
The printable reference `matter-reference/Matter-matterjs-server-Reference.pdf` is the source of the
[matterjs-server reference](matterjs-reference/README.md) section.

## At a glance

| | |
|---|---|
| Language / runtime | Rust 2024 edition, tokio multi-threaded runtime |
| HTTP | axum 0.8, aide (OpenAPI 3.1), axum-server, tower-http (trace, catch-panic) |
| Database | PostgreSQL through Diesel 2.4 + diesel-async + deadpool; embedded migrations run at startup |
| Matter | matterjs-server WebSocket API, schema 11–15 accepted, hand-written client on tokio-tungstenite (rustls) |
| Real time | Server-sent events (`GET /api/v1/devices/events`) |
| Auth | Bearer UUID token per authorized device, stored as SHA-256; admin flag for management routes |
| Discovery | mDNS `_ghiotta._tcp` published through the host's Avahi over D-Bus (zbus); server id in TXT |
| Errors | RFC 9457 `application/problem+json` everywhere |
| Packaging | Multi-arch Docker image (amd64, arm64) built on tags, running as `nobody` |

## Reading paths

- **Building a client app:** [Discovery](features/discovery.md) → [HTTP API](features/http-api.md) → [Devices](features/devices.md) →
  [Actions](features/actions.md) → [Event stream](features/event-stream.md) → [API types](data-model/api-types.md) →
  [Gotchas § API clients](gotchas.md#api-clients).
- **Working on the server:** [Architecture](architecture/README.md) → [Runtime](architecture/runtime.md) →
  [Algorithms](algorithms/README.md) → [Development](development.md).
- **Adding a device type or cluster:** [Projection](algorithms/projection.md) →
  [Capabilities](algorithms/capabilities.md) → [Internal Matter types](data-model/matter-types.md) →
  [Cluster reference](matterjs-reference/clusters/README.md).
- **Running it:** [Getting started](getting-started.md) → [Operations](operations.md).

## Conventions in these pages

- Paths are relative to the repository root; code references look like `src/devices/hub.rs`.
- API paths omit the `/api/v1` prefix where the context is clear.
- A device id is written `node:endpoint`, e.g. `5:1`.
- Matter attribute paths are `endpoint/cluster/attribute` in decimal, e.g. `1/6/0` (OnOff on endpoint 1).
- Diagrams are Mermaid; GitHub, GitLab and most IDEs render them.
