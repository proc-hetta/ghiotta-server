# Gotchas

[← Index](README.md)

Traps found while building ghiotta-server, grouped by where they bite. Each says what goes wrong and what the code
does about it.

- [Matter and devices](#matter-and-devices)
- [matterjs-server protocol](#matterjs-server-protocol)
- [API clients](#api-clients)
- [Database](#database)
- [Deployment](#deployment)
- [Rust and tooling](#rust-and-tooling)

## Matter and devices

| Gotcha | Consequence | How it's handled |
|---|---|---|
| **Devices don't always match their device type.** A "Dimmable Light" may lack LevelControl features; an Extended Color Light may not do HS. | Fields and actions based on the device type would lie. | The device type decides only the `kind`; every field and action follows the attributes and `AcceptedCommandList` actually reported. |
| **Endpoints appear before their attributes** (mid-interview, bridges adding children). | A half-built device with no state. | An endpoint without its kind's main attribute is skipped until it arrives. |
| **`MoveToLevel` is ignored while the light is off** unless ExecuteIfOff is effectively set (mask bit + override bit, else the `Options` attribute). | "Set brightness" silently does nothing. | `set_brightness` uses `moveToLevelWithOnOff`; `set_brightness_only` sends ExecuteIfOff in mask and override. |
| **ColorControl obeys the same ExecuteIfOff rule.** | Colour changes on an off light are dropped. | Colour commands always send `optionsMask = optionsOverride = EXECUTE_IF_OFF`. |
| **`MoveToLevelWithOnOff` to the minimum level switches the light off.** | "Set 1 %" turns it off. | `set_brightness` sends at least `MinLevel + 1`, which still reads as 1 % on the usual 1–254 range. |
| **Fading out with `MoveToLevelWithOnOff` leaves the light at its minimum level.** | The next `on` comes back at 1 %. | `on`/`off` are sent as such: the device fades by itself over `OnOffTransitionTime` and restores the level. |
| **Mounted relays may call themselves plugs**, always so before Matter 1.4. | A wall relay shown as a plug. | `subtype` follows the Device Library's heuristic and is absent when it can't tell. |
| **`optionsMask` / `optionsOverride` are mandatory fields** (conformance M). | Omitting them is a malformed command. | Always sent (0 when unused). |
| **ColorControl `transitionTime` is not nullable**, unlike LevelControl's. | `null` is rejected. | Colour commands send 0 (instant); level commands send `null` (device default). |
| **More mireds = warmer.** `ColorTempPhysicalMinMireds` is the coldest white. | Swapped kelvin limits. | `min_kelvin` comes from the max mireds and vice versa. |
| **Covers count percent *closed*** (0 = fully open, 10000 = closed). | UI shows 70 % open as 30 %. | The API speaks % **open** both ways. |
| **`BatPercentRemaining` is in half-percent** (0–200). | Battery shows double. | `ceil(v / 2)`. |
| **Illuminance is log-scaled**: `10000·log10(lux) + 1`, 0 = below range. | Nonsense lux values. | Converted; 0 → 0 lux. |
| **Pressure is in 0.1 kPa**, which is hPa. | | Passed through unchanged as hPa. |
| **`StartUpOnOff = null` means "previous state"**, not "unknown". | Treating `null` as missing loses the most common setting. | Mapped to `previous`; an attribute set to `null` is stored, not removed, in the cache. |
| **BooleanState means different things per device type**: contact sensor `true` = closed; leak detector `true` = water. | One field can't represent both. | `contact` and `leak` are separate fields chosen by device type. |
| **Thermostat: FanControl is a *client* cluster** on the Thermostat device type (it drives a separate fan). | Looking for fan modes on a plain thermostat finds nothing, correctly. | Fan fields come only from a FanControl *server* on the same endpoint (e.g. RoomAirConditioner). |
| **Thermostats may report min > max limits.** | `clamp` panics. | `value.max(min).min(max)` instead of `clamp`. |
| **Setpoint writes outside limits** answer `CONSTRAINT_ERROR` (0x87). | Writes fail. | Clamped first; 0x87 still maps to 422. |
| **`AcceptedCommandList` may be missing** on some devices. | No actions shown. | Fallback to the attributes of the command's feature; `trigger_effect` only when listed. |
| **Bridged devices have their own reachability** (`57/17 Reachable`), independent of the bridge node's `available`. | A dead bridged lamp looks online. | `online` also checks `Reachable` on the endpoint or the endpoint whose `PartsList` contains it; actions to an unreachable device are refused (503). |
| **A command's result is usually `null`**; the new state arrives later as `attribute_updated`. | Reading state right after the 202 returns the old value. | The API returns 202 and the event stream delivers the change. |
| **A timeout doesn't mean the command didn't run.** | Retrying a toggle can toggle twice. | No automatic retries of state-changing commands. |
| **Thread battery sensors are often sleepy (ICDs)**: reads and commands wait for the next check-in. | Slow or timed-out requests. | Reads come from the cache; commands to them can hit 504. |
| **Setup PINs `00000000`, `11111111` … `99999999`, `12345678`, `87654321` are forbidden** by the specification. | Commissioning fails after discovery. | Rejected locally with 422. |

## matterjs-server protocol

| Gotcha | Consequence | How it's handled |
|---|---|---|
| **Frames have no type tag.** An error frame also has `message_id`. | A naive parser reads errors as successes. | Untagged enum tried in order (`Error` before `Success`); `SuccessResponse` has `deny_unknown_fields`. |
| **New server releases add events** (`network_topology_updated`, `camera_*`…). | Strict parsing breaks on upgrade. | Unknown events become `UnknownEvent` and are ignored; a known event with malformed data is a warning. |
| **`#[serde(other)]` only works on unit variants** with adjacent tagging. | A catch-all variant in `MatterEvent` rejects events with `data`. | The catch-all lives in `Incoming` (`UnknownEvent { event }`). |
| **`server_info` arrives unprompted** on connect, and changes arrive as `server_info_updated`. | Sending `server_info` is redundant. | Never sent; the handshake reads the first frame. |
| **Events can arrive before the `start_listening` response.** | Dropped or misordered updates. | Buffered and applied after the nodes. |
| **`server_shutdown` arrives before the socket closes.** | Waiting for the close delays reconnecting. | Ends the session at once. |
| **Half-open TCP connections look alive for minutes**; tokio-tungstenite doesn't ping. | Silent outage. | Ping every 20 s, no pong by the next tick ends the session; 20 s send timeout. |
| **Frames queued during an outage would be sent after reconnecting.** | A light turns on minutes late. | Connection epochs: stale frames are dropped and their callers fail at once. |
| **64-bit integers** (node ids, fabric ids, event numbers, timestamps) exceed 2^53. | Precision loss through `f64` or in JavaScript. | Parsed as `u64`; fabric ids are returned as hex strings; `node_id` is a JSON number (real ids are small). |
| **Test nodes (≥ 0xFFFFFFFE00000000) and group ids don't fit `i64`.** | `BIGINT` overflow. | Stored with `cast_signed`: same 64 bits, read back exactly. |
| **Struct encoding differs by direction**: node data is tag-keyed (`{"0":257}`), command payloads are name-keyed. | Wrong keys are ignored or rejected. | `DeviceTypeStruct` reads tags; command structs use matter.js camelCase names. |
| **Field-less commands need `{}`**, not `null`. | Rejected payload. | Empty braced structs (`On {}`). |
| **Bitmaps go over the wire as numbers.** bitflags' serde support writes flag names. | Rejected payload. | `numeric_bitmap!` conversions. |
| **Tenths-of-a-second fields cap at 0xFFFE**: 0xFFFF is the null value. | A long `on_for` becomes "null". | Capped; `on_for` limited to 6553 s. |
| **matterjs-server refuses a `command_name` the endpoint doesn't offer** with `InvalidArguments` (8) before sending. | Looks like our bug (500). | Capability check first; 8 without a reason is treated as our bug on purpose. |
| **One malformed node in `start_listening`** would fail the whole list. | No devices at all. | `VecSkipError`: the node is skipped and logged. |
| **matterjs-server started with empty storage** reports none of our nodes. | Auto-cleanup would wipe all names and presets. | Unknown nodes are only logged; removal is explicit. |
| **A slow WebSocket client makes matterjs-server drop `node_event`s**, or close the connection. | Lost events. | The reader never waits on consumers (broadcast, synchronous send). |

## API clients

| Gotcha | What to do |
|---|---|
| **202 means accepted, not applied.** | Update the UI from the event stream (or optimistic UI reconciled by it). |
| **Absent ≠ `null`** in `DeviceState`. | Absent: the device doesn't have the feature (hide the control). `null`: it has it but has no value now (show "—"). |
| **`actions` is the contract.** | Show only controls whose action is listed; anything else is 422. |
| **Every event carries full state.** | Replace, don't merge. Ignore nothing: a `snapshot` can arrive at any time (after lag). |
| **`removed` uses the device id, `preset_removed` the preset id (a number).** | Route by event name. |
| **No `Last-Event-ID` replay.** | On reconnect, wait for the new `snapshot`. |
| **Browser `EventSource` can't send `Authorization`.** | Use a native client or a fetch-based SSE reader. |
| **The stream ends when your device is disabled.** | Treat a 401 on reconnect as "logged out". |
| **`POST /presets/{id}/apply` is 200 even when devices fail.** | Check `results[].error`. |
| **Brightness 0 doesn't exist.** | Use `off`. `set_brightness` also turns the device on; `set_brightness_only` doesn't. |
| **Colour temperature is clamped, not rejected**, inside the valid domain. | Read back `color_temperature.kelvin`. |
| **Device ids are strings** `"node:endpoint"`; node ids in `/matter/nodes/{node_id}` are numbers. | |
| **Commissioning can take minutes** (default discovery 5 min + 60 s). | Set a long client timeout and show progress. |
| **A taken name doesn't fail commissioning.** | Check `name_conflict` in the 201. |
| **Validation errors are 400; refused values are 422.** | 400: fix the request shape. 422: the value or the device state is the problem. |

## Database

| Gotcha | Consequence | How it's handled |
|---|---|---|
| **There is no unauthenticated way to create the first admin.** | Fresh installs are locked out. | Insert it with SQL (see [Getting started](getting-started.md#creating-the-first-admin)). |
| **Removing the last enabled admin** would lock everyone out of management. | | Transaction with `FOR UPDATE` on admins; 422. |
| **`presets.id` is `GENERATED ALWAYS AS IDENTITY`.** | Inserting explicit ids fails. | Use `OVERRIDING SYSTEM VALUE` when restoring data by hand. |
| **The hash-tokens migration is irreversible.** | `diesel migration revert` fails at that step. | By design: plain tokens can't be recovered. |
| **Names were once per node.** | | The per-endpoint migration moved them to endpoint 1. |
| **Postgres's unique-violation messages name internal constraints.** | Leaking schema details. | 409 with "already in use by another entry". |
| **Long Matter calls holding a pooled connection** exhaust the pool. | 503s for everyone. | Commissioning and removal take the connection after the Matter call. |
| **`statement_timeout` would cut long migrations.** | Failed startup on big tables. | Migrations run on a connection with timeouts disabled. |
| **One server instance per database is assumed** (the preset-write lock is in memory). | Two instances could publish preset changes out of order. | Run one instance. |

## Deployment

| Gotcha | What to do |
|---|---|
| **The default bind address is `127.0.0.1:8000`.** In a container nothing can reach it. | Set `GHIOTTA_BIND_ADDRESS=0.0.0.0:8000`. |
| **matterjs-server needs host networking** (mDNS, IPv6 link-local) and BLE for new devices. | Run it with `--network host`; give it a Bluetooth adapter or BLE proxy. |
| **Test devices fail attestation.** | Start matterjs-server with `--enable-test-net-dcl` for development devices. |
| **nginx buffers SSE.** | The response sends `X-Accel-Buffering: no`; also set `proxy_buffering off` and long read timeouts. |
| **Compression breaks SSE.** | Exclude `text/event-stream`. |
| **`wss://` needs root certificates.** | The image installs `ca-certificates`. |
| **Without `GHIOTTA_LOG` only errors are logged.** | Set `GHIOTTA_LOG=info`. |
| **Home Assistant sharing the same matterjs-server** may set the default fabric label first. | Pin it with `--default-fabric-label`. |
| **mDNS doesn't cross Docker's bridge network.** A container can't announce itself on the LAN. | Discovery goes through the host's Avahi over the mounted D-Bus socket; the container stays on the bridge. |
| **Root in the container is root on the host's system bus** once the socket is mounted. | Keep the image's non-root user: [Discovery § Host requirements](features/discovery.md#host-requirements). |
| **AppArmor or SELinux can block D-Bus from a container** (Ubuntu, Fedora, RHEL; not Raspberry Pi OS, whose kernel has it off). The log shows `Can't advertise over mDNS through Avahi`. | [Discovery § Host requirements](features/discovery.md#host-requirements). |
| **Two mDNS responders on one host** (systemd-resolved with `MulticastDNS=yes` next to Avahi). Avahi warns "Detected another IPv4 mDNS stack" and renames the host (`cobalt-5.local`). | [Discovery § Host requirements](features/discovery.md#host-requirements). |
| **avahi-daemon installed but disabled** (Arch); ghiotta-server waits for it meanwhile. | [Discovery § Host requirements](features/discovery.md#host-requirements). |
| **Avahi publishes on every interface**, Docker bridges and VPNs included. LAN clients still get only LAN addresses: answers are per interface. | Optional: [Discovery § Host requirements](features/discovery.md#host-requirements). |
| **Without Avahi or the socket, discovery warns at every retry** (up to once a minute). | `GHIOTTA_MDNS_ENABLED=false`. |
| **A copied compose file or environment copies `GHIOTTA_SERVER_ID`**: two servers with one id look like one to clients. | Generate a new id for every installation, and for a server whose database was recreated (its tokens are gone). |
| **Docker Desktop has no host D-Bus.** | Discovery can't work there; Linux hosts only. |

## Rust and tooling

| Gotcha | Consequence | How it's handled |
|---|---|---|
| **rustls panics when several crypto providers are compiled in** and none is installed. | `wss://` panics at runtime. | `make_server` installs aws-lc-rs explicitly. |
| **Handler function names are OpenAPI `operationId`s.** | Renaming a handler changes the API document and generated clients. | Don't rename; diff `/openapi.json` before and after such changes. |
| **`///` on unit-enum variants turns `enum: [...]` into `oneOf` of consts**; on `Action`, strum copies them to `ActionKind`. | Schema churn. | Variant comments stay `//`. |
| **`#[api_route]` requires async handlers.** | clippy's `unused_async` fires. | Allowed (`#![expect]`) in `routes/mod.rs`. |
| **parking_lot locks must never be held across `.await`.** | Deadlocks or `!Send` futures. | Only map operations under them; values are taken out before replying. |
| **The SSE route has no aide `OperationOutput`.** | Undocumented response. | `NoApi<…>` + `document_event_stream` in the route's `transform`. |
| **Windows has no Unix signals.** | Doesn't build on Windows. | `ShutdownSignals` has a Ctrl+C / Ctrl+Break variant. |
| **pedantic clippy is on** (`[lints.clippy]` in `Cargo.toml`), CI uses `-D warnings`. | | Fix or `#[expect(..., reason = "…")]`. |
| **`target/` grows large** (≈ 12 GB with incremental builds). | Full disks. | `CARGO_INCREMENTAL=0` for test runs. |
