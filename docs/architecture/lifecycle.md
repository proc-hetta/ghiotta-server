# Lifecycle: startup and shutdown

[← Architecture](README.md)

## Startup

```mermaid
sequenceDiagram
    autonumber
    participant M as main
    participant S as make_server
    participant PG as PostgreSQL
    participant MC as MatterClient
    participant H as Devices (hub)
    participant R as removal watcher
    participant D as discovery
    participant AX as axum-server

    M->>M: tracing (GHIOTTA_LOG), envy GHIOTTA_* → AppConfig, validate
    M->>M: log config (db_url redacted)
    M->>M: ShutdownSignals::register()
    Note over M: a failure here exits before serving
    M->>S: make_server(config, shutdown)
    S->>S: install rustls aws-lc-rs provider
    S->>PG: build pool (statement and idle timeouts, jit off)
    S->>PG: run pending migrations (no timeouts, spawn_blocking)
    S->>MC: spawn(url, request_timeout, child token)
    Note over MC: returns at once, connects in the background
    S->>PG: load names, load presets (one connection)
    S->>D: spawn(config, child token)
    Note over D: publishes through Avahi<br/>in the background (Linux)
    S->>H: spawn(matter, names, presets, child token)
    S->>R: spawn forget_removed_nodes
    S->>S: AppState, router under /api/v1, OpenAPI, layers
    S-->>M: service
    M->>M: spawn watch_shutdown(handle, token, signals)
    M->>AX: bind(GHIOTTA_BIND_ADDRESS).serve(service)
```

- **matterjs-server is optional at startup.** `MatterClient::spawn` returns immediately; the HTTP server starts with
  the status `Connecting` and devices appear once the first handshake completes.
- **The database is not.** Pool creation, migrations and loading names/presets fail startup (exit code 1) after the
  10 s pool timeout if PostgreSQL can't be reached.
- **Neither is Avahi.** Discovery waits for it and retries in the background. Invalid mDNS settings (no
  `GHIOTTA_SERVER_ID`, an empty or over-long `GHIOTTA_MDNS_NAME` or `GHIOTTA_MDNS_HOST`) fail startup earlier, in
  `AppConfig::validate`, before the database is touched.
- **The hub starts with an empty device map** and flushes immediately (`deadline = now`), so `GET /devices` is
  empty until the first `start_listening` resync is projected.
- **The removal watcher checks once right after subscribing** if already connected, because the first resync usually
  happens while names and presets are loading, before it subscribes.

## Connection to matterjs-server

```mermaid
stateDiagram-v2
    [*] --> Connecting
    Connecting --> Connected: handshake OK<br/>(server_info compatible,<br/>start_listening answered)
    Connecting --> Disconnected: connect error, handshake timeout (30 s),<br/>closed, server_shutdown
    Connecting --> Incompatible: schema outside 11–15
    Connected --> Disconnected: socket error, close, no pong,<br/>send timeout, server_shutdown
    Connected --> Incompatible: server_info_updated<br/>with incompatible schema
    Disconnected --> Connecting: after backoff 1 s → 30 s
    Incompatible --> Connecting: after 30 s
    Connected --> [*]: shutdown
    Disconnected --> [*]: shutdown
```

Details in [Matter connection](../algorithms/matter-connection.md).

## Shutdown

```mermaid
sequenceDiagram
    autonumber
    participant OS as OS signal
    participant W as watch_shutdown
    participant T as CancellationToken
    participant SSE as SSE streams
    participant HUB as hub / removal / connection tasks
    participant AX as axum-server

    OS->>W: SIGINT / SIGTERM / SIGQUIT (Ctrl+C / Ctrl+Break on Windows)
    W->>T: cancel()
    T-->>SSE: take_until(shutdown) ends every stream
    T-->>HUB: tasks return, the connection reports "shutting down"
    W->>AX: graceful_shutdown(15 s)
    AX->>AX: stop accepting, wait for in-flight requests
    alt still open after 15 s
        AX->>AX: close remaining connections
    end
    AX-->>W: serve() returns
    Note over AX: main logs "Goodbye", exit code 0
```

Discovery stops with the token; the service disappears from the LAN when the process exits and its D-Bus connection
closes (Avahi frees a vanished client's entries), also after a crash.

The token is cancelled **before** the graceful shutdown: otherwise every open SSE stream would hold the shutdown for
the whole 15 s grace period. The connection task, on cancellation, fails every pending request with `Disconnected`.

A second signal does nothing special (forcing an immediate exit on a second signal was considered and rejected).
