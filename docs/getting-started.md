# Getting started

[← Index](README.md)

## Requirements

| Component | Version | Notes |
|---|---|---|
| Rust | stable, edition 2024 (the Docker build uses `rust:1.99`) | `cargo fmt`, `cargo clippy` for development |
| PostgreSQL | any supported release with `sha256()` (11+) | the hash-tokens migration uses `sha256(uuid_send(…))` |
| matterjs-server | **1.6.1** (WebSocket schema 15); schemas 11–15 accepted | needs BLE (`--bluetooth-adapter` or `--ble-proxy`) to commission Thread and new Wi-Fi devices |
| Thread border router | optional | only for Matter-over-Thread devices |
| avahi-daemon on the host | optional, Linux | for [mDNS discovery](features/discovery.md); the system D-Bus socket is mounted into the container |

ghiotta-server does not need matterjs-server to be up to start: it keeps reconnecting in the background and
reports the connection on `GET /api/v1/matter/status`. It does need the database: startup fails after 10 s if
PostgreSQL is unreachable.

```mermaid
flowchart LR
    env["GHIOTTA_* environment"] --> start["ghiotta-server starts"]
    start --> db{"PostgreSQL<br/>reachable?"}
    db -->|"no (10 s)"| fail["exit 1<br/>(password redacted in the log)"]
    db -->|"yes"| mig["run pending migrations"]
    mig --> load["load names and presets"]
    load --> serve["serve HTTP on GHIOTTA_BIND_ADDRESS"]
    start -.->|"background, never blocks"| ws["connect to matterjs-server<br/>retry 1 s → 30 s"]
    load -.->|"background, never blocks (Linux)"| mdns["advertise over mDNS through Avahi<br/>retry 2 s → 60 s"]
```

## Configuration

All settings are environment variables with the `GHIOTTA_` prefix (read with `envy` into `AppConfig`,
`src/config.rs`). Durations use humantime syntax: `500ms`, `10s`, `5m`, `1h 30m`.

| Variable | Default | Meaning |
|---|---|---|
| `GHIOTTA_DB_URL` | **required** | PostgreSQL URL, e.g. `postgres://ghiotta:secret@db/ghiotta`. Kept in a `SecretString`, so the logged config shows `[REDACTED]`. |
| `GHIOTTA_BIND_ADDRESS` | `127.0.0.1:8000` | HTTP listen address. **Set `0.0.0.0:8000` in a container**, or nothing outside it can connect. |
| `GHIOTTA_DB_STATEMENT_TIMEOUT` | `30s` | Postgres `statement_timeout` for every pooled connection. Migrations run without it. |
| `GHIOTTA_DB_IDLE_IN_TRANSACTION_TIMEOUT` | `60s` | Postgres `idle_in_transaction_session_timeout`. |
| `GHIOTTA_MATTER_WS_URL` | `ws://127.0.0.1:5580/ws` | matterjs-server WebSocket. `wss://` works (rustls, native root certificates). |
| `GHIOTTA_MATTER_REQUEST_TIMEOUT` | `10s` | Time limit of an ordinary request to matterjs-server, queueing included. |
| `GHIOTTA_MATTER_COMMISSION_TIMEOUT` | `5m` | How long commissioning looks for a device (sent as `discovery_timeout_s`); the HTTP request waits this plus 60 s. |
| `GHIOTTA_SERVER_ID` | (none) | **Required while discovery is on.** UUID identifying this installation to clients (TXT `id`): generate it once, e.g. with `uuidgen`, and keep it. |
| `GHIOTTA_MDNS_ENABLED` | `true` | Advertise the server over mDNS through the host's Avahi (Linux). See [Discovery](features/discovery.md). |
| `GHIOTTA_MDNS_NAME` | `Ghiotta` | Service instance name, 1–63 bytes. |
| `GHIOTTA_MDNS_PORT` | the bind port | Port clients connect to: the reverse proxy's or the published one. |
| `GHIOTTA_MDNS_SCHEME` | `http` | `http` or `https`: what clients connect with on that port. |
| `GHIOTTA_MDNS_HOST` | (none) | Domain clients should connect to instead of the mDNS host name, sent as TXT `host`. |
| `GHIOTTA_LOG` | (none: errors only) | `tracing` filter, e.g. `info`, `ghiotta_server=debug,tower_http=info`. Not part of `AppConfig`. |

Fixed values (constants in the code) are listed in [Runtime § Tunables](architecture/runtime.md#tunables).

## Running locally

```bash
# 1. PostgreSQL
docker run -d --name ghiotta-pg -e POSTGRES_PASSWORD=pw -p 5432:5432 postgres:17

# 2. matterjs-server (host networking: Matter needs mDNS and IPv6 on the LAN)
docker run -d --name matter-server --network host \
  -v matter-data:/data ghcr.io/matter-js/matterjs-server:1.6.1

# 3. ghiotta-server
export GHIOTTA_DB_URL=postgres://postgres:pw@localhost:5432/postgres
export GHIOTTA_LOG=info
cargo run --features openapi
```

With the `openapi` feature the server also serves the OpenAPI document at `/openapi.json` and Swagger UI at
`/swagger` (both at the root, not under `/api/v1`). Without it neither route exists.

## Creating the first admin

Every route needs a token, and only admins can create authorized devices, so the first admin is inserted directly
in the database. The device (or you) generates a random UUID token; the table stores only its SHA-256:

```sql
INSERT INTO authorized_devices (name, admin, token_hash)
VALUES ('admin-phone', true, sha256(uuid_send('6f1c2a7e-3b4d-4c8e-9a1f-2d3e4f5a6b7c'::uuid)));
```

```bash
curl -H "Authorization: Bearer 6f1c2a7e-3b4d-4c8e-9a1f-2d3e4f5a6b7c" \
     http://localhost:8000/api/v1/authorized-devices/self
```

From then on, more devices are registered through `POST /api/v1/authorized-devices` with an admin token (see
[Authorized devices](features/authorized-devices.md)). The name must be 5–30 characters.

## First steps with devices

```bash
TOKEN=6f1c2a7e-3b4d-4c8e-9a1f-2d3e4f5a6b7c
API=http://localhost:8000/api/v1

curl -H "Authorization: Bearer $TOKEN" $API/matter/status            # connected?
curl -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
     -d '{"code":"MT:Y.K9042C00KA0648G00","name":"Kitchen"}' $API/matter/commission
curl -H "Authorization: Bearer $TOKEN" $API/devices                   # list
curl -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
     -d '{"action":"set_brightness","brightness":40}' $API/devices/5:1/actions
curl -N -H "Authorization: Bearer $TOKEN" $API/devices/events         # live stream
```

## Docker

The `Dockerfile` builds a release binary in `rust:1.99-slim-trixie` and copies it into `debian:trixie-slim` with
only `ca-certificates` (for `wss://`). Nothing links libpq or OpenSSL: Postgres goes through tokio-postgres and TLS
through rustls. `.dockerignore` keeps `target/`, `.git`, `docs/` and `docs.zip` out of the build context.

The image runs as user `65534:65534` (`nobody`): the server needs no privileges (it listens on 8000 and writes no
files), and it keeps the host's D-Bus out of root's hands when the socket is mounted for [discovery](features/discovery.md).

```yaml
# docker-compose.yml (example)
services:
  db:
    image: postgres:17
    environment: { POSTGRES_USER: ghiotta, POSTGRES_PASSWORD: secret }
    volumes: [pg:/var/lib/postgresql/data]
  matter-server:
    image: ghcr.io/matter-js/matterjs-server:1.6.1
    network_mode: host
    volumes: [matter:/data]
  ghiotta:
    image: <registry>/ghiotta-server:1
    environment:
      GHIOTTA_DB_URL: postgres://ghiotta:secret@db/ghiotta
      GHIOTTA_BIND_ADDRESS: 0.0.0.0:8000
      GHIOTTA_MATTER_WS_URL: ws://host.docker.internal:5580/ws
      GHIOTTA_LOG: info
      GHIOTTA_SERVER_ID: <a UUID, generated once with uuidgen>
    extra_hosts: ["host.docker.internal:host-gateway"]
    volumes:
      # mDNS discovery through the host's Avahi (Linux hosts with avahi-daemon)
      - /run/dbus/system_bus_socket:/run/dbus/system_bus_socket
    ports: ["8000:8000"]
volumes: { pg: {}, matter: {} }
```

`db` is reached by name on the compose network and publishes no port. Without Avahi on the host, drop the socket
volume and set `GHIOTTA_MDNS_ENABLED: "false"` (then `GHIOTTA_SERVER_ID` isn't needed).

### Behind Traefik

Traefik terminates TLS and routes to ghiotta-server on the compose network; discovery advertises Traefik's port:

```yaml
  traefik:
    image: traefik:v3
    command:
      - --providers.docker=true
      - --providers.docker.exposedbydefault=false
      - --entrypoints.websecure.address=:443
    ports: ["443:443"]
    volumes: [/var/run/docker.sock:/var/run/docker.sock:ro]
  ghiotta:
    # as above, without `ports`
    environment:
      GHIOTTA_MDNS_PORT: "443"
      GHIOTTA_MDNS_SCHEME: https
    labels:
      traefik.enable: "true"
      traefik.http.routers.ghiotta.rule: PathPrefix(`/api`)
      traefik.http.routers.ghiotta.entrypoints: websecure
      traefik.http.routers.ghiotta.tls: "true"
      traefik.http.services.ghiotta.loadbalancer.server.port: "8000"   # the image declares no port
```

Commissioning answers only after discovery and pairing (up to 6 min) and the event stream stays open: don't set a
`responseHeaderTimeout` or a write timeout shorter than that in Traefik. With a certificate for a real domain, set
`GHIOTTA_MDNS_HOST` to it so clients connect by that name.

## Continuous integration

```mermaid
flowchart LR
    push["git push (any branch)<br/>or pull request"] --> lint["Lint workflow"]
    lint --> fmt["cargo fmt --all --check"]
    lint --> clippy["cargo clippy --locked --all-targets<br/>--all-features -- -D warnings<br/>(pedantic on, in Cargo.toml)"]
    tag["git push tag"] --> docker["Docker workflow"]
    docker --> buildx["buildx linux/amd64 + linux/arm64"]
    buildx --> hub["push to Docker Hub<br/>tags: major, major.minor, version"]
```

Tags are semantic versions (`1.2.3` → image tags `1`, `1.2`, `1.2.3`). Registry credentials come from the
`REGISTRY_USERNAME` / `REGISTRY_PASSWORD` repository secrets.
