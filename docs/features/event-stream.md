# Event stream

[← Features](README.md) · algorithm: [Change feed](../algorithms/change-feed.md)

`GET /api/v1/devices/events` is a [server-sent events](https://html.spec.whatwg.org/multipage/server-sent-events.html)
stream: one `snapshot` with every device and preset, then every change. Any authorized device can open it and
receives every device.

## Events

| `event:` | `data` | When |
|---|---|---|
| `snapshot` | `{seq, connected, devices: DeviceState[], presets: Preset[]}` | first, and again after the client fell behind |
| `device` | `{seq, device: DeviceState}` | a device appeared or changed (full state) |
| `removed` | `{seq, id}` | a device disappeared (node or endpoint removed, or no longer a supported device) |
| `connection` | `{seq, connected}` | matterjs-server connected or disconnected |
| `preset` | `{seq, preset: Preset}` | a preset was created or changed (full preset) |
| `preset_removed` | `{seq, id}` | a preset was deleted (also when node removal leaves it empty) |

```text
event: snapshot
id: 1042
data: {"seq":1042,"connected":true,"devices":[{"id":"5:1","name":"Kitchen","kind":"light","online":true,"on":true,"brightness":60,…}],"presets":[{"id":1,"name":"Evening","devices":[…]}]}

event: device
id: 1043
data: {"seq":1043,"device":{"id":"5:1","name":"Kitchen","kind":"light","online":true,"on":false,…}}

event: removed
id: 1044
data: {"seq":1044,"id":"5:1"}

event: connection
id: 1045
data: {"seq":1045,"connected":false}

: keep-alive comment every 15 s
```

## Client contract

```mermaid
stateDiagram-v2
    [*] --> Connecting
    Connecting --> Synced: event snapshot → replace everything
    Synced --> Synced: device / preset → replace that item<br/>removed / preset_removed → delete it<br/>connection → update the banner
    Synced --> Synced: snapshot (fell behind) → replace everything
    Synced --> Reconnecting: stream ended or network error
    Reconnecting --> Connecting: retry with backoff
    Connecting --> Unauthorized: 401
    Connecting --> Unavailable: 503 hub stopped
    Unavailable --> Reconnecting
```

- **Full states, not deltas.** Every `device` event carries the complete `DeviceState`; replace what you hold.
  Duplicate or late events can't corrupt the view.
- **Only real changes.** An attribute report that doesn't change the projected state produces no event; bursts are
  batched to one event per device every ~75 ms.
- **`seq` increases by one per published update**, shared by devices, presets and connection events. `id:` is `seq`,
  for debugging. `Last-Event-ID` replay isn't supported: a reconnecting client simply gets a new snapshot.
- **Falling behind is not fatal.** A client more than 1024 updates behind gets a fresh `snapshot` instead of being
  disconnected.

## When the stream ends

| Cause | What the client sees |
|---|---|
| Server shutdown | stream closes; reconnect later |
| The caller's authorized device is disabled or deleted | stream closes; the reconnect gets 401 |
| The revocation channel overflowed | stream closes; the reconnect is checked again |
| The device hub stopped (bug) | stream closes; the reconnect gets 503 |

## Proxies and clients

- The response sends `X-Accel-Buffering: no` so nginx doesn't buffer it. Exclude `text/event-stream` from any
  compression layer.
- A keep-alive comment every 15 s keeps idle connections open through NATs and proxies; set proxy read timeouts above
  that.
- Native clients (Flutter, iOS, Android) can send the `Authorization` header. A browser's `EventSource` cannot.
- In OpenAPI the route is documented as `text/event-stream` with the `DeviceEvent` schema.
