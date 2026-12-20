# Architecture

[← Index](../README.md) · [Runtime](runtime.md) · [Lifecycle](lifecycle.md) · [Error handling](error-handling.md) ·
[Security](security.md)

## Layers

ghiotta-server is one process with three layers. Each knows only the one below it.

```mermaid
flowchart TB
    subgraph server["ghiotta-server"]
        routes["<b>routes/</b> · HTTP + SSE handlers<br/>/devices, /presets, /matter, /authorized-devices"]
        devices["<b>devices/</b> · Devices (device hub)<br/>Matter nodes → domain devices<br/>actions, presets, change feed"]
        matter["<b>matter/</b> · MatterClient<br/>matterjs-server WebSocket protocol<br/>connection, requests, node cache, events"]
        db["<b>db/</b> · Diesel queries<br/>names, presets, authorized devices"]
        models["<b>models/</b> · API types<br/>DeviceState, Action, Preset, events…"]
        routes -->|"State#lt;Devices#gt;"| devices
        routes -->|"State#lt;MatterClient#gt;<br/>admin routes only"| matter
        routes -->|"PgConnection / State#lt;PgPool#gt;"| db
        devices -->|"typed calls"| matter
        matter -.->|"broadcast#lt;Arc#lt;NodeUpdate#gt;#gt;<br/>+ node cache snapshot"| devices
        routes --- models
        devices --- models
        db --- models
    end
    matter <-->|"one WebSocket for the whole server"| mjs["matterjs-server 1.6.1"]
    db <--> pg[("PostgreSQL")]
```

Rules between layers:

- **`matter/`** knows the WebSocket protocol and Matter ids, and nothing about the product. No percentages, no
  kelvin, no device kinds.
- **`devices/`** holds the product features. It never builds WebSocket frames; it only uses `MatterClient`'s typed
  calls (`invoke::<C>`, `write_attribute::<A>`, `node`, `nodes`, `watch`, `status`).
- **`routes/`** sees domain types from `models/` and the `Devices` handle, plus a few admin pass-throughs to
  `MatterClient` (commissioning, node removal, server status).
- **`db/`** owns SQL. Route files hold only handlers and the request/response structs used by that one file.

No Rust crate exists for the matterjs-server protocol (`matterctl` is a native controller that would replace
matterjs-server; `matter-js-rs` is unrelated), so `matter/` is written by hand on top of `tokio-tungstenite`.

## Module map

```mermaid
flowchart LR
    main["main.rs<br/>tracing, config, signals"] --> server["server.rs<br/>make_server, finish_router"]
    server --> state["state.rs<br/>AppState, Revocations"]
    server --> routes
    server --> node_removal["node_removal.rs<br/>forget_node, forget_removed_nodes"]
    server --> discovery["discovery/<br/>mod.rs · spawn, session<br/>avahi.rs · D-Bus proxies"]
    subgraph routes["routes/"]
        r_dev["devices.rs"]
        r_pre["presets.rs"]
        r_mat["matter.rs"]
        r_auth["authorized_devices.rs"]
    end
    subgraph devices_mod["devices/"]
        d_mod["mod.rs · Devices"]
        d_hub["hub.rs · Hub task"]
        d_proj["projection.rs"]
        d_cap["capabilities.rs"]
        d_act["actions.rs"]
        d_attr["attributes.rs"]
        d_units["units.rs"]
        d_es["event_stream.rs"]
        d_err["error.rs"]
    end
    subgraph matter_mod["matter/"]
        m_mod["mod.rs · MatterClient"]
        m_conn["connection.rs · task"]
        m_cache["cache.rs · NodeCache"]
        m_proto["protocol.rs"]
        m_cmds["commands.rs"]
        m_comm["commissioning.rs"]
        m_cl["clusters/*.rs"]
        m_dt["device_types.rs"]
        m_err["error.rs"]
    end
    subgraph db_mod["db/"]
        db_m["mod.rs · pool, migrations"]
        db_n["device_names.rs"]
        db_p["presets.rs"]
        db_a["authorized_devices.rs"]
        db_s["schema.rs"]
    end
    routes --> devices_mod
    routes --> m_mod
    routes --> db_mod
    routes --> extractors["extractors.rs<br/>TokenSession, PgConnection"]
    routes --> openapi["openapi.rs"]
    routes --> responses["responses.rs · Created"]
    extractors --> errors["errors.rs · ApiError"]
    d_mod --> d_hub --> d_proj --> d_cap
    d_mod --> d_act --> d_cap
    d_proj --> d_attr
    d_proj --> d_units
    d_act --> d_units
    m_mod --> m_conn
    m_mod --> m_cache
    m_conn --> m_proto
    m_mod --> m_cmds --> m_cl
    node_removal --> d_mod
    node_removal --> db_mod
```

| Path | Responsibility |
|---|---|
| `src/main.rs` | Logging (`GHIOTTA_LOG`), config from the environment, signal handlers, axum-server bind and serve. Returns an `ExitCode`. |
| `src/lib.rs` | Module declarations only. |
| `src/config.rs` | `AppConfig` with defaults (`serde_inline_default`) and humantime durations; `validate` checks what deserializing doesn't (with discovery on: the server id is set, mDNS name and host lengths). |
| `src/state.rs` | `AppState` (`#[derive(FromRef)]`) and `Revocations`. |
| `src/server.rs` | `make_server`: crypto provider, pool, migrations, `MatterClient`, `Devices`, removal watcher, discovery, router. `finish_router`: OpenAPI, layers. `API_PREFIX = "/api/v1"`. |
| `src/discovery/` | mDNS advertisement through the host's Avahi: `spawn` (settings, TXT), the retry loop and session; `avahi.rs` has the zbus proxies. See [Discovery](../features/discovery.md). |
| `src/shutdown.rs` | `ShutdownSignals` (Unix: SIGINT/SIGTERM/SIGQUIT; Windows: Ctrl+C/Ctrl+Break), `watch_shutdown`. |
| `src/node_removal.rs` | `forget_node` (shared with `DELETE /matter/nodes/{id}`) and the `forget_removed_nodes` watcher. |
| `src/errors.rs` | `ApiError` → problem+json, the central `problem_for_plain_errors` middleware, status classification. |
| `src/extractors.rs` | `PgConnection`, `TokenSession<AuthorizedDeviceToken \| AdminToken>` and their OpenAPI docs. |
| `src/responses.rs` | `Created<T>`: 201 with a `Location` header, documented. |
| `src/openapi.rs` | `problems` and the status groups (`BY_ID`, `BODY`, `TAKEN`, `REFUSED`, `MATTER`, `HUB_STOPPED`), bearer scheme, SSE and commissioning docs. |
| `src/routes/` | Handlers. **Handler names are OpenAPI operation ids: don't rename them.** |
| `src/models/` | API types shared across modules; their `///` comments become OpenAPI descriptions. |
| `src/db/` | Pool, migrations, `schema.rs` (Diesel CLI output), one module per table group with `…Row` structs. |
| `src/devices/` | The device hub and everything that turns Matter nodes into devices and actions into commands. |
| `src/matter/` | The matterjs-server client: connection task, protocol types, cache, typed clusters. |

## Shared state

```mermaid
classDiagram
    class AppState {
        +AppConfig config
        +PgPool db_pool
        +MatterClient matter
        +Devices devices
        +CancellationToken shutdown
        +Revocations revocations
    }
    class MatterClient {
        -Arc~Inner~ inner
        +call(command) Response
        +call_with_timeout(command, timeout) Response
        +invoke(node, endpoint, command) Response
        +write_attribute(node, endpoint, value)
        +commission(code, ip, timeout) MatterNode
        +status() StatusReceiver
        +watch() NodeSnapshotAndReceiver
        +node(id) MatterNode
        +nodes() NodeMap
        +is_connected() bool
    }
    class Devices {
        -MatterClient matter
        -Arc~Hub~ hub
        +all() DeviceStateList
        +get(id) DeviceState
        +watch() DeviceSnapshotAndReceiver
        +perform(id, action)
        +freeze(ids) PresetEntryList
        +apply(preset) ResultList
        +set_names(names)
        +set_preset(preset)
        +remove_preset(id)
        +forget_node(node)
        +lock_presets() MutexGuard
    }
    class Revocations {
        -Sender~i32~ sender
        +revoke(id)
        +revoked(id) Future
    }
    AppState *-- MatterClient
    AppState *-- Devices
    AppState *-- Revocations
    Devices o-- MatterClient : clone
```

Every field is a cheap `Clone` handle (an `Arc` inside), reached in handlers as `State<…>` through
`#[derive(FromRef)]`. There is no custom "connected" extractor (racy: the connection can drop right after the
check, and `MatterError::Disconnected` already maps to 503) and no `Extension` (checked only at runtime).

## Request path

```mermaid
flowchart LR
    req["HTTP request"] --> trace["TraceLayer<br/>(INFO request/response)"]
    trace --> panic["CatchPanicLayer<br/>→ 500 problem+json"]
    panic --> ext["Extension(Arc#lt;OpenApi#gt;)"]
    ext --> mapr["map_response(problem_for_plain_errors)<br/>plain errors → problem+json"]
    mapr --> router["Router /api/v1/…"]
    router --> extract["extractors<br/>path · TokenSession · PgConnection · Valid#lt;Json#gt;"]
    extract --> handler["handler"]
    handler --> resp["Json / 201 Created / 202 / 204 / SSE<br/>or ApiError → problem+json"]
```

Layers are listed outermost first. `map_response` is innermost so it sees axum's own `Body` before any other layer
wraps it.

## Further reading

- [Runtime](runtime.md): background tasks, channels, locks and the constants that tune them.
- [Lifecycle](lifecycle.md): startup and shutdown, step by step.
- [Error handling](error-handling.md): from a failure anywhere to an HTTP status.
- [Security](security.md): tokens, roles, revocation, secrets.
