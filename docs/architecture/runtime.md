# Runtime: tasks, channels and locks

[← Architecture](README.md)

## Tasks

Besides the request handlers, five long-lived tasks run for the life of the process.

```mermaid
flowchart TB
    subgraph tasks["Long-lived tasks"]
        conn["<b>Matter connection task</b><br/>matter/connection.rs · run()<br/>WebSocket I/O, handshake, ping, reconnects"]
        hub["<b>Device hub task</b><br/>devices/hub.rs · run()<br/>re-projects dirty nodes every 75 ms"]
        removal["<b>Removal watcher</b><br/>node_removal.rs · forget_removed_nodes()<br/>node_removed → forget names and presets"]
        disc["<b>Discovery</b><br/>discovery/mod.rs · run()<br/>publishes through Avahi, retries"]
        shut["<b>Shutdown watcher</b><br/>shutdown.rs · watch_shutdown()<br/>signal → cancel + graceful shutdown"]
    end
    subgraph handlers["Per request"]
        h["HTTP handlers"]
        sse["SSE streams<br/>(one per client)"]
    end
    h -->|"mpsc Outgoing (256)"| conn
    conn -->|"oneshot reply per message_id"| h
    conn -->|"broadcast NodeUpdate (1024)"| hub
    conn -->|"broadcast NodeUpdate (1024)"| removal
    conn -->|"watch ConnectionStatus"| hub
    conn -->|"watch ConnectionStatus"| h
    hub -->|"broadcast DeviceUpdate (1024)"| sse
    h -->|"broadcast authorized-device id (16)<br/>Revocations"| sse
    shut -->|"CancellationToken"| conn
    shut -->|"CancellationToken"| hub
    shut -->|"CancellationToken"| removal
    shut -->|"CancellationToken"| disc
    shut -->|"CancellationToken"| sse
```

| Task | Started in | Ends when |
|---|---|---|
| Matter connection | `MatterClient::spawn` (in `make_server`) | shutdown token (child) cancelled |
| Device hub | `Devices::spawn` → `Hub::spawn` | shutdown, or the Matter feeds close; a drop guard then closes the device update channel |
| Removal watcher | `make_server` (`tokio::spawn(forget_removed_nodes(…))`) | shutdown, or the node feed closes |
| Discovery | `discovery::spawn` (in `make_server`), Linux and `GHIOTTA_MDNS_ENABLED` only | shutdown |
| Shutdown watcher | `main` | after the first signal |

Migrations run once at startup inside `spawn_blocking` (Diesel's migration harness is synchronous).

## Channels

| Channel | Type · capacity | From → to | Notes |
|---|---|---|---|
| `Inner.outgoing` | `mpsc<Outgoing>` · 256 | callers → connection task | Each frame carries the connection `epoch` it was made for; stale ones are dropped and their callers fail at once. |
| `Inner.pending` | `HashMap<u64, oneshot::Sender>` | connection task → caller | One reply slot per `message_id`; a drop guard removes it if the caller goes away. |
| `Inner.status` | `watch<ConnectionStatus>` | connection task → hub, `/matter/status`, `is_connected` | `Connecting`, `Connected(ServerInfo)`, `Disconnected(reason)`, `Incompatible(ServerInfo)`. |
| `Inner.updates` | `broadcast<Arc<NodeUpdate>>` · 1024 | node cache → hub, removal watcher | Sent under the cache's write lock; a slow receiver gets `Lagged`. |
| `HubState.updates` | `broadcast<Arc<DeviceUpdate>>` · 1024 | hub → SSE streams | `None` once the hub task has stopped. |
| `Revocations` | `broadcast<i32>` · 16 | authorized-device routes → SSE streams | A lagging receiver ends its stream: the client reconnects and is checked again. |
| shutdown | `CancellationToken` (+ child tokens) | `watch_shutdown` → everything | Cancelled on the first signal, before the graceful shutdown starts. |

## Locks

```mermaid
flowchart LR
    subgraph sync["parking_lot (never held across .await)"]
        p["Inner.pending · Mutex"]
        c["Inner.cache · RwLock#lt;NodeCache#gt;"]
        hs["Hub.state · RwLock#lt;HubState#gt;"]
        lm["LOGGED_MALFORMED · Mutex (global)"]
    end
    subgraph asyncl["tokio (held across .await)"]
        pw["Hub.preset_writes · Mutex#lt;()#gt;<br/>preset writes and node removal"]
    end
    subgraph dbl["PostgreSQL row locks"]
        adm["enabled admins · FOR UPDATE"]
        pr["preset row · FOR UPDATE"]
    end
```

- **Short locks are `parking_lot`.** They guard map operations only: no poisoning to handle, and none is ever held
  across an `.await` (`complete` takes the slot out of the map and releases the lock before replying).
- **Writers broadcast while holding the write lock.** This is what makes *snapshot + subscribe* gapless: a reader
  that takes the read lock, subscribes and clones the state gets exactly "everything up to `seq`", and the receiver
  gets exactly "everything after". See [Change feed](../algorithms/change-feed.md).
- **Projection runs outside the hub lock.** `Hub::flush` projects dirty nodes first and takes the write lock only to
  compare and publish.
- **`preset_writes` orders preset changes.** A route holds it while saving to the database and then updating the hub,
  so concurrent changes reach the hub in the order they were committed. `forget_node` holds it too, because it
  changes presets. This assumes one server instance.
- **Database locks protect invariants across requests.** Authorized-device `PATCH`/`DELETE` lock every enabled admin
  (`FOR UPDATE`) so two concurrent demotions can't leave zero admins; `update_preset` locks its row.

## Tunables

Constants in the code (not configurable):

| Constant | Value | Where | Purpose |
|---|---|---|---|
| `MIN_BACKOFF` / `MAX_BACKOFF` | 1 s / 30 s | `matter/connection.rs` | Reconnect delay, doubling; reset after a successful handshake. Incompatible servers are retried every 30 s. |
| `HANDSHAKE_TIMEOUT` | 30 s | `matter/connection.rs` | Connect + `server_info` + `start_listening` (all nodes). |
| `PING_INTERVAL` | 20 s | `matter/connection.rs` | Ping every tick; no pong by the next tick ends the session. Missed ticks are delayed, not bunched. |
| `SEND_TIMEOUT` | 20 s | `matter/connection.rs` | A WebSocket send taking longer means a stuck connection. |
| `MAX_LOGGED_FRAME` | 500 chars | `matter/connection.rs` | Unparseable frames are logged cut to this length. |
| outgoing queue | 256 | `matter/mod.rs` | Frames waiting for the connection task. |
| `UPDATES_CAPACITY` | 1024 | `matter/mod.rs`, `devices/hub.rs` | How far a receiver may fall behind before `Lagged`. |
| `FLUSH_DELAY` | 75 ms | `devices/hub.rs` | Batching window for device updates. |
| `COMMISSION_MARGIN` | 60 s | `matter/commissioning.rs` | Added to the discovery timeout for pairing and interview. |
| `KEEP_ALIVE` | 15 s | `routes/devices.rs` | SSE comment interval. |
| `SHUTDOWN_GRACE_PERIOD` | 15 s | `shutdown.rs` | Time open connections get after a signal. |
| `MIN_BACKOFF` / `MAX_BACKOFF` | 2 s / 60 s | `discovery/mod.rs` | Retry delay of the mDNS advertisement, doubling; reset once the service is established. |
| `MAX_NAME_LEN` | 63 bytes | `discovery/mod.rs` | `GHIOTTA_MDNS_NAME`: one DNS label. |
| `MAX_HOST_LEN` | 250 bytes | `discovery/mod.rs` | `GHIOTTA_MDNS_HOST`: a TXT string is 255 bytes with `host=`. |
| pool wait / create timeout | 10 s | `server.rs` | Getting or opening a database connection. |
| `NAME_MAX_LEN` | 64 | `routes/mod.rs` | Device and preset names. |
| `COMMISSION_NAME_MAX_LEN` | 60 | `routes/mod.rs` | Leaves room for the " N" suffix of multi-device nodes. |
| `MAX_ON_SECONDS` | 6553 | `devices/actions.rs` | `on_for`: tenths of a second up to 0xFFFE. |
| `MAX_PLAIN_ERROR_LEN` | 64 KiB | `errors.rs` | Largest plain-text error body turned into a problem `detail`. |
| Revocations capacity | 16 | `state.rs` | Pending revocation announcements. |

## Concurrency guarantees

| Guarantee | How |
|---|---|
| A command queued during an outage is never sent after reconnecting | connection epoch: frames carry it, the task drops stale ones |
| A cancelled HTTP request leaves no reply slot behind | `PendingGuard` drop guard |
| No device update is missed or duplicated between a snapshot and the stream | broadcast under the write lock + `seq` filtering |
| A slow SSE client never slows the server | broadcast; on `Lagged` it gets a fresh snapshot |
| The WebSocket reader never waits on consumers | broadcast `send` is synchronous and never blocks |
| Preset changes reach the hub in commit order | `preset_writes` async mutex |
| At least one enabled admin always exists | `FOR UPDATE` on admins + check inside the transaction |
| A stopped hub is visible, not silent | drop guard sets `updates = None`: streams end, `watch()` fails with 503 |
