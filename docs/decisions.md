# Design decisions

[← Index](README.md)

Short records of the choices that shape the code: what was decided and why. Dates are when the
decision was made.

| # | Decision | Status |
|---:|---|---|
| 1 | [Sit in front of matterjs-server, with a hand-written client](#1-sit-in-front-of-matterjs-server-with-a-hand-written-client) | adopted |
| 2 | [One WebSocket, a node cache, no polling](#2-one-websocket-a-node-cache-no-polling) | adopted |
| 3 | [Devices are endpoints; kinds from device types, fields from attributes](#3-devices-are-endpoints-kinds-from-device-types-fields-from-attributes) | adopted |
| 4 | [Actions answer 202 without waiting for the new state](#4-actions-answer-202-without-waiting-for-the-new-state) | adopted 2026-12-19 |
| 5 | [Server-sent events with full states and a projection hub](#5-server-sent-events-with-full-states-and-a-projection-hub) | adopted 2026-12-19 |
| 6 | [Names per endpoint, in a separate table](#6-names-per-endpoint-in-a-separate-table) | adopted 2026-12-19 |
| 7 | [One commissioning endpoint, mode from the code's shape](#7-one-commissioning-endpoint-mode-from-the-codes-shape) | adopted 2026-12-19 |
| 8 | [Presets frozen from live state, mirrored in the hub](#8-presets-frozen-from-live-state-mirrored-in-the-hub) | adopted |
| 9 | [Client-generated UUID tokens, stored as SHA-256](#9-client-generated-uuid-tokens-stored-as-sha-256) | adopted |
| 10 | [One error classification for HTTP and per-device results](#10-one-error-classification-for-http-and-per-device-results) | adopted |
| 11 | [Never delete data on an unexplained absence](#11-never-delete-data-on-an-unexplained-absence) | adopted |
| 12 | [Discovery through the host's Avahi, over D-Bus](#12-discovery-through-the-hosts-avahi-over-d-bus) | adopted 2026-12-20 |
| 13 | [The image runs as nobody](#13-the-image-runs-as-nobody) | adopted 2026-12-20 |

## 1. Sit in front of matterjs-server, with a hand-written client

**Context.** A Matter controller (fabric, commissioning, CASE sessions, subscriptions, Thread) is a large piece of
software. matterjs-server provides one behind a WebSocket API.

**Decision.** Run matterjs-server 1.6.1 next to ghiotta-server and talk to it over one WebSocket. Write the client by
hand on tokio-tungstenite: no crate exists for this protocol (`matterctl` is a native controller that would replace
matterjs-server; `matter-js-rs` is unrelated).

**Consequences.** ghiotta-server stays small and product-focused; Matter upgrades are matterjs-server upgrades. The
schema range (11–15) is checked at every connection.

## 2. One WebSocket, a node cache, no polling

**Decision.** `start_listening` on every (re)connect returns every node and subscribes to every change. State reads
come from the cache; `read_attribute` is reserved for rare forced refreshes. Reconnect = full resync.

**Why.** matterjs-server already keeps a subscription to every node; polling would add latency and radio traffic.

## 3. Devices are endpoints; kinds from device types, fields from attributes

**Decision.** A device is an endpoint. The Descriptor device type decides only the `kind`; optional fields and actions
follow the attributes and accepted commands the endpoint actually reports. `FeatureMap` isn't needed: each feature
brings its own attributes.

**Why.** Real devices don't always implement what their type promises. Multi-channel relays need a device per channel.

## 4. Actions answer 202 without waiting for the new state

**Decision.** `POST /devices/{id}/actions` returns 202 once the device has accepted the command. Values outside the
device's range are clamped; values outside the domain are rejected.

**Alternatives.** Waiting for the attribute report (slow, and transitions report in steps) or returning the predicted
state (wrong when the device clamps or refuses).

## 5. Server-sent events with full states and a projection hub

**Decision.** One hub task projects Matter events into device updates for the whole server, deduplicates them and
batches bursts (75 ms). Clients get a snapshot, then full-state updates; on lag, a fresh snapshot. Every authorized
device receives every device (no `?devices=` filter or per-device permissions yet; they can be added as one stream
step without changing the event format).

**Why.** Cost proportional to events, not events × clients. Full states make duplicates and reordering harmless and
remove the need for `Last-Event-ID` replay. Raw `attribute_updated` events are deliberately not exposed: they would
tie clients to Matter ids and units and leave no place to deduplicate.

**Alternatives.** WebSockets to clients (bidirectional not needed; SSE works through proxies and has a simple
reconnect story).

## 6. Names per endpoint, in a separate table

**Decision.** `smart_devices` keyed by `(node_id, endpoint_id)`, migrated from per-node names (existing names went to
endpoint 1). Names are loaded into the hub and applied on every projection. Uniqueness is the database's `UNIQUE`
constraint, with no check-then-insert.

## 7. One commissioning endpoint, mode from the code's shape

**Decision.** `POST /matter/commission` infers the mode: QR (BLE only if the payload advertises it), manual code
(BLE + IP), setup PIN (IP only). Credentials are stored first if given. Names are saved after commissioning; a
conflict returns 201 with `name_conflict: true`.

**Why.** matterjs-server's three dashboard dialogs differ only in `network_only` and in storing credentials first.

## 8. Presets frozen from live state, mirrored in the hub

**Decision.** Admins create presets from devices' current state (no hand-written target states); presets are stored
as `jsonb` and mirrored in the hub so reads and SSE never hit the database. Apply runs every device in parallel and
returns 200 with per-device results. Writes are serialized by an async mutex so the hub sees them in commit order.

**Why.** Freezing guarantees a preset contains only states the device can be put in. Per-device results avoid a
single HTTP status for a partially successful operation.

## 9. Client-generated UUID tokens, stored as SHA-256

**Decision.** The device generates its UUID token; the server stores `sha256(uuid bytes)`, unique and indexed.

**Alternatives rejected.** argon2 (a salted hash can't be looked up: every request would verify against every row);
server-generated tokens (dropped in review); restricting to v4 UUIDs.

## 10. One error classification for HTTP and per-device results

**Decision.** `DeviceErrorKind::from(&MatterError)` (device status first, then commissioning reason, then server error
code) is the only classification. HTTP statuses derive from it; preset apply reports it. Our own bugs (`Protocol`,
`InvalidArguments`/`InvalidCommand` without a reason) are 500. Verified identical to the previous tables on 706 error
combinations when it was introduced.

## 11. Never delete data on an unexplained absence

**Decision.** Nodes removed while ghiotta-server was disconnected, or in updates it fell behind on, are only logged.
`node_removed` events seen live are acted on.

**Why.** A matterjs-server started with empty or different storage would otherwise erase every name and preset.

## 12. Discovery through the host's Avahi, over D-Bus

**Context.** Clients should find the server on the LAN by themselves. mDNS multicast doesn't cross Docker's bridge
network, and the deployment target (Raspberry Pi OS) runs avahi-daemon.

**Decision.** ghiotta-server stays on the bridge network and asks the host's Avahi, over the mounted system D-Bus
socket, to publish `_ghiotta._tcp` with the server id, version, API prefix and scheme in TXT. The D-Bus client is
zbus (pure Rust, tokio) with hand-written proxies for Avahi's `Server` and `EntryGroup`. Discovery never blocks
startup: it waits for Avahi and retries in the background.

**Why.** The container keeps its network isolation, so PostgreSQL stays on the compose network and Traefik routes
with ordinary labels. The host keeps one mDNS responder. Avahi frees a vanished client's entries, so the service
disappears even when the process is killed. Checked on a real host: non-root publishing, LAN-only addresses seen from
a phone, collisions, Avahi restarts, `kill -9`.

**Alternatives rejected.**
- A built-in responder (`mdns-sd`) with the container on the host network: a second responder next to Avahi and
  matterjs-server, PostgreSQL reachable only through a socket volume, Traefik on the host network too, and the
  service lingering until its TTL after a crash.
- `zeroconf` / `astro-dnssd` (libavahi-client): C libraries and bindgen in a pure-Rust build.
- A separate mDNS container or a static Avahi `.service` file: advertises while ghiotta-server is down and can't
  carry the server id; the label-driven images publish host names, not DNS-SD services.

## 13. The image runs as nobody

**Decision.** `USER 65534:65534` in the Dockerfile.

**Why.** The server needs no privileges: it listens on 8000 (Docker allows lower ports to any user anyway) and writes
no files. Root in the container would be root on the host's system bus once its socket is mounted for discovery.
Checked against the root image: same startup, `wss://` certificates, HTTP serving and graceful shutdown.
