# Security

[← Architecture](README.md)

## Model

ghiotta-server has no users or passwords. Each client **device** (a phone, a wall panel) is an *authorized device*
with a random UUID token it generated itself and an `admin` flag.

| Role | Can |
|---|---|
| authorized device | read devices and presets, perform actions, apply presets, open the event stream, read itself (`/authorized-devices/self`) |
| admin | everything above, plus: manage authorized devices, rename devices, create/change/delete presets, commission and remove nodes, read the Matter server status |

## Token check

```mermaid
sequenceDiagram
    autonumber
    participant C as Client
    participant X as TokenSession extractor
    participant DB as PostgreSQL
    participant H as Handler

    C->>X: Authorization: Bearer #lt;uuid#gt;
    alt header missing or not Bearer
        X-->>C: 401 + WWW-Authenticate: Bearer
    end
    X->>X: Uuid::parse_str(token)
    alt not a UUID
        X-->>C: 401
    end
    X->>X: sha256(16 UUID bytes)
    X->>DB: SELECT … WHERE token_hash = $1 AND enabled
    alt no row (unknown or disabled)
        X-->>C: 401
    end
    opt admin route (AdminToken)
        alt admin = false
            X-->>C: 403
        end
    end
    X->>H: AuthorizedDevice
```

- **Hashing.** The table stores `token_hash = SHA-256(uuid bytes)`, unique and indexed; the plain token never reaches
  the database. Tokens are random 122-bit values, so a fast unsalted hash is enough. A salted password hash (argon2)
  was rejected: it can't be looked up, so every request would have to verify against every device.
- **The same hash in SQL and Rust.** Migration `2026-12-21-000000_hash_tokens` computed `sha256(uuid_send(token))`
  for existing rows; `db::authorized_devices::token_hash` computes the same bytes. Its `down.sql` refuses to run:
  tokens can't be recovered from hashes.
- **Disabled = unknown.** A disabled device gets 401, not 403, so its token reveals nothing.
- **Each request checks the database.** There is no session cache: disabling a device takes effect on its next
  request.

## Revocation of open streams

An SSE stream outlives the request that checked its token. When an admin disables or deletes an authorized device,
the route announces its id on `Revocations` (a broadcast in `AppState`), and every stream opened by that device ends.

```mermaid
sequenceDiagram
    participant A as Admin
    participant R as PATCH/DELETE /authorized-devices/{id}
    participant RV as Revocations (broadcast)
    participant S as SSE stream of device {id}
    participant D as Device {id}

    D->>S: GET /devices/events (token valid)
    S-->>D: snapshot, updates…
    A->>R: {"enabled": false}
    R->>R: transaction: lock admins, update, check one admin remains
    R->>RV: revoke(id)
    RV-->>S: id matches → revoked() resolves
    S-->>D: stream ends
    D->>S: reconnects → 401
```

A receiver that lags behind the 16-slot revocation channel ends its stream too (it can't know whether its id was
among the missed announcements); the client reconnects and is checked again.

## Admin lock-out protection

`PATCH` and `DELETE` on authorized devices run in a transaction that locks every enabled admin (`FOR UPDATE`),
applies the change and counts the enabled admins. If none would remain, the transaction rolls back with 422
"at least one enabled admin must remain". The lock makes two concurrent demotions serialize instead of each seeing
one admin left.

## Secrets

| Secret | Handling |
|---|---|
| `GHIOTTA_DB_URL` | `secrecy::SecretString`: `[REDACTED]` in the logged config and in `Debug` |
| Authorized device tokens | only their SHA-256 is stored; never logged |
| Wi-Fi password, Thread dataset (commissioning) | forwarded to matterjs-server, which stores them; not stored by ghiotta-server |
| Database error messages | not returned to clients (they name internal constraints); unique violations say "already in use by another entry" |
| 5xx causes | logged only, never in the response body |

## Transport

ghiotta-server serves plain HTTP. Put it behind a TLS-terminating reverse proxy for anything beyond a trusted LAN
(see [Operations](../operations.md#reverse-proxy)). The connection to matterjs-server can use `wss://` (rustls,
aws-lc-rs provider, the OS's root certificates).

## Container and host D-Bus

The image runs as `65534:65534` (`nobody`). For [discovery](../features/discovery.md) the host's system bus socket is
mounted into the container, and the bus identifies a client by its uid: root in the container would be root on the
host's bus (it could, for example, ask systemd to start units). As `nobody`, ghiotta-server has an ordinary user's
rights there; Avahi's default policy lets any user publish services, so it needs nothing more. Don't run the
container as root while the socket is mounted.

What is advertised is public on the LAN: the service name, the port, the server id, version, API prefix and scheme.
None of it grants access; every request still needs a token.

## Not covered

- Per-device permissions: every authorized device sees and controls every device (a `?devices=` filter or
  per-device permissions can be added as one stream step later).
- Rate limiting and brute-force protection: tokens are 122 random bits.
- Browser clients: `EventSource` can't send an `Authorization` header; a web frontend would need cookies or a
  short-lived query token.
