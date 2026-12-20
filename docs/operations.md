# Operations & troubleshooting

[← Index](README.md)

## Deployment topology

```mermaid
flowchart LR
    subgraph lan["LAN"]
        clients["apps / panels"]
        subgraph host["server host"]
            proxy["reverse proxy<br/>TLS, :443"]
            gs["ghiotta-server<br/>:8000"]
            pg[("PostgreSQL")]
            mjs["matterjs-server<br/>:5580, host network,<br/>Bluetooth"]
            avahi["avahi-daemon<br/>mDNS :5353"]
        end
        br["Thread border router"]
        dev["Matter devices"]
    end
    clients -->|"HTTPS"| proxy --> gs
    gs -->|"D-Bus: publish _ghiotta._tcp"| avahi
    avahi -.->|"mDNS: proxy's port, server id"| clients
    gs --> pg
    gs <-->|"ws"| mjs
    mjs <--> dev
    mjs <--> br
```

## Logging

`GHIOTTA_LOG` takes a `tracing` filter. Useful settings:

| Setting | Shows |
|---|---|
| `info` | startup, config (secrets redacted), connection changes, every HTTP request and response (tower-http), node removals |
| `ghiotta_server=debug,info` | plus ignored frames and unknown events |
| `ghiotta_server::matter=trace,info` | plus every matterjs-server event (verbose) |

Messages worth knowing:

| Level | Message | Meaning |
|---|---|---|
| INFO | `Connected to matterjs-server 1.6.1 (schema 15), N nodes` | handshake done |
| WARN | `matterjs-server connection lost: <reason>. Retrying in 2s` | reconnecting with backoff |
| ERROR | `matterjs-server schema X (minimum Y) is not supported` | incompatible server; retried every 30 s |
| WARN | `Unparseable frame from matterjs-server: …` | a frame we couldn't parse (first 500 chars); a request may time out |
| WARN | `Malformed matterjs-server event attribute_updated: …` | a known event with unexpected data; that node's cache may be stale until its next update |
| WARN | `Skipping a node matterjs-server sent: …` | a node in `start_listening` didn't parse |
| WARN | `node N: unexpected value for attribute ep/cl/attr: …` | logged once per node and path |
| WARN | `matterjs-server doesn't know nodes …, which still have names or presets` | possible removal while disconnected; see [Node removal](features/node-removal.md) |
| ERROR | `Device hub stopped; device updates are no longer available` | bug: the hub task ended; streams get 503 until restart |
| ERROR | `Handler panicked: …` | bug: a handler panicked; the client got 500 |
| WARN | `Couldn't name the devices of node N: …` | commissioning succeeded but names weren't saved |
| INFO | `Advertising "Ghiotta" (_ghiotta._tcp, port 443) through Avahi` | discovery published (again, after a reconnect or rename) |
| INFO | `Waiting for Avahi on the system D-Bus to advertise over mDNS` | the bus is reachable but avahi-daemon isn't running yet |
| WARN | `mDNS name "Ghiotta" is taken; using "Ghiotta #2"` | another service on the LAN or host has the name |
| WARN | `Can't advertise over mDNS through Avahi: <reason>. Retrying in Ns` | no bus socket, Avahi left or restarted, D-Bus denied (AppArmor, SELinux); retried up to once a minute |
| INFO | `mDNS discovery goes through Avahi, on Linux only: not advertising` | not Linux (development) |

4xx responses are logged at WARN and 5xx at ERROR with their cause.

## Health checks

| Check | How |
|---|---|
| Process up, database reachable | any authenticated request, e.g. `GET /api/v1/authorized-devices/self` (needs a DB query) |
| matterjs-server connected | `GET /api/v1/matter/status` → `state: connected` (admin) |
| Devices reachable | `online` per device, or `connection` events on the stream |

There is no unauthenticated health endpoint; a TCP check on the port only proves the process listens.

## Reverse proxy

```nginx
location /api/v1/devices/events {
    proxy_pass http://127.0.0.1:8000;
    proxy_http_version 1.1;
    proxy_set_header Connection "";
    proxy_buffering off;            # ghiotta-server also sends X-Accel-Buffering: no
    proxy_read_timeout 1h;          # keep-alive comments arrive every 15 s
    gzip off;
}
location /api/ {
    proxy_pass http://127.0.0.1:8000;
    proxy_read_timeout 7m;          # commissioning: 5 min discovery + 60 s
}
```

## Troubleshooting

```mermaid
flowchart TD
    s{"Symptom"} -->|"every device online = false"| a{"/matter/status state?"}
    a -->|"disconnected"| a1["check GHIOTTA_MATTER_WS_URL, matterjs-server running,<br/>reason in the status / logs"]
    a -->|"incompatible"| a2["matterjs-server schema outside 11–15:<br/>use 1.6.x"]
    a -->|"connected"| a3["nodes unavailable: device power, network,<br/>Thread border router"]
    s -->|"GET /devices is empty"| b{"connected?"}
    b -->|"no"| a
    b -->|"yes"| b1["no supported device types, or endpoints<br/>still being interviewed; check the logs for<br/>skipped nodes or malformed values"]
    s -->|"action returns 422"| c["not in the device's actions, or value out of domain:<br/>read detail"]
    s -->|"action returns 503"| d["matterjs-server disconnected, node not ready,<br/>bridge reports unreachable, device busy"]
    s -->|"action returns 504"| e["device didn't answer in 10 s: sleepy Thread device,<br/>weak link; the command may still have run"]
    s -->|"stream connects but<br/>never updates"| f["proxy buffering or compression"]
    s -->|"commission 404"| g["device not discoverable: not in pairing mode,<br/>BLE missing on matterjs-server, wrong network"]
    s -->|"commission 422"| h["wrong code, malformed payload, or attestation:<br/>test devices need --enable-test-net-dcl"]
    s -->|"startup fails after 10 s"| i["PostgreSQL unreachable or wrong GHIOTTA_DB_URL"]
    s -->|"every request 401"| j["token unknown or disabled;<br/>header must be Authorization: Bearer #lt;uuid#gt;"]
    s -->|"clients don't find<br/>the server"| k{"log says?"}
    k -->|"Advertising …"| k1["avahi-browse -rt _ghiotta._tcp on the LAN;<br/>same network and subnet as the client;<br/>a second mDNS responder (systemd-resolved)"]
    k -->|"Can't advertise …"| k2["socket mounted? avahi-daemon running?<br/>busctl --system status org.freedesktop.Avahi;<br/>AppArmor / SELinux denials"]
    k -->|"nothing"| k3["GHIOTTA_MDNS_ENABLED=false, or GHIOTTA_LOG below info"]
```

| Status | Likely cause | First thing to check |
|---|---|---|
| 401 | missing/unknown/disabled token | `GET /authorized-devices/self` with the token |
| 403 | admin route, non-admin token | the device's `admin` flag |
| 409 | name or token taken | the existing entries |
| 422 | refused value or state (`detail` says why) | the device's `actions`, `modes`, `fan_modes`, `online` |
| 500 | our bug (malformed request to matterjs-server, unexpected data, panic) | ERROR log line |
| 502 | matterjs-server or device failure; database failure | ERROR log line |
| 503 | matterjs-server disconnected; node not ready; device busy; pool exhausted; hub stopped | `/matter/status`, pool usage |
| 504 | device timeout | the device's link quality; sleepy device |

Behind Traefik, see [Getting started § Behind Traefik](getting-started.md#behind-traefik): no buffering is needed,
but no response or write timeout may be shorter than commissioning (6 min) or the event stream.

## Discovery

```bash
avahi-browse -rt _ghiotta._tcp                    # from a Linux machine on the LAN, or the host
busctl --system status org.freedesktop.Avahi      # is Avahi on the bus?
journalctl -u avahi-daemon                        # "Detected another IPv4 mDNS stack", host name conflicts
```

Each instance on the LAN must have its own name; a clash is resolved by renaming (`Ghiotta #2`), which clients see as
a second server unless they match on TXT `id`.

## Backups and restore

Back up PostgreSQL (names, presets, authorized devices) **and** matterjs-server's storage volume (fabric, nodes,
credentials) together: names and presets refer to node ids that only matterjs-server's storage gives meaning to.
Restoring one without the other makes ghiotta-server log unknown nodes (it doesn't delete anything).

## Upgrading

- **ghiotta-server:** pending migrations run at startup. The hash-tokens migration can't be reverted.
- **matterjs-server:** schemas 11–15 are accepted. Newer servers with an unknown schema are reported as
  `incompatible` and retried every 30 s; new events are ignored safely. Update the
  [matterjs-server reference](matterjs-reference/README.md) and re-check the integration for a new release.
