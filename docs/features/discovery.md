# Discovery (mDNS)

[← Features](README.md) · code: `src/discovery/`

Clients find the server on the LAN without being told its address: ghiotta-server advertises a DNS-SD service,
`_ghiotta._tcp`, over mDNS. It doesn't answer mDNS itself: it asks the host's **Avahi** daemon, over the system D-Bus,
to publish the service, so the container stays on an ordinary bridge network.

```mermaid
flowchart LR
    subgraph host["Linux host"]
        subgraph bridge["compose network"]
            gs["ghiotta-server<br/>(non-root)"]
            pg[("PostgreSQL")]
            tr["reverse proxy"]
        end
        sock["/run/dbus/system_bus_socket<br/>(mounted into ghiotta-server)"]
        dbus["dbus-daemon (system bus)"]
        avahi["avahi-daemon<br/>:5353 on the host's interfaces"]
    end
    client["apps / panels on the LAN"]
    gs -- "EntryGroupNew, AddService, Commit" --> sock --> dbus --> avahi
    avahi -- "Ghiotta._ghiotta._tcp.local<br/>→ host.local:443, TXT" --> client
    client -- "HTTPS" --> tr --> gs
    gs --- pg
```

## The service

| Field | Value |
|---|---|
| Type | `_ghiotta._tcp` |
| Instance name | `GHIOTTA_MDNS_NAME` (default `Ghiotta`); `Ghiotta #2`, … if the name is taken on the LAN |
| Host | the host's own mDNS name (`<hostname>.local`) and its addresses, as Avahi publishes them |
| Port | `GHIOTTA_MDNS_PORT`, default the port of `GHIOTTA_BIND_ADDRESS` |

TXT records:

| Key | Example | Meaning |
|---|---|---|
| `id` | `8134f6d9-7d21-4ba0-87ca-1bfabbc6bd15` | `GHIOTTA_SERVER_ID`: set once per installation, the same across restarts and address changes. A client stores it when pairing and recognizes the server by it later. |
| `version` | `0.2.0` | ghiotta-server version |
| `api` | `/api/v1` | API prefix |
| `scheme` | `https` | `GHIOTTA_MDNS_SCHEME`: what to connect with on that port |
| `host` | `home.example.com` | only with `GHIOTTA_MDNS_HOST`: a domain to connect to instead of the mDNS host name, e.g. the one a TLS certificate is issued for |

A client builds the base URL as `{scheme}://{host or the resolved address}:{port}{api}`.

Avahi answers on each interface with that interface's addresses: a phone on the LAN sees the host's LAN addresses,
not those of Docker networks or VPNs on the same host.

## Configuration

| Variable | Default | Meaning |
|---|---|---|
| `GHIOTTA_SERVER_ID` | **required** while discovery is on | the TXT `id`: a UUID generated once per installation (e.g. with `uuidgen`) and kept; a new one when the database is recreated, since the tokens are gone |
| `GHIOTTA_MDNS_ENABLED` | `true` | `false` turns discovery off |
| `GHIOTTA_MDNS_NAME` | `Ghiotta` | instance name, 1–63 bytes (checked with the other settings at startup) |
| `GHIOTTA_MDNS_PORT` | the bind port | the port clients connect to: the reverse proxy's or the published one |
| `GHIOTTA_MDNS_SCHEME` | `http` | `http` or `https` |
| `GHIOTTA_MDNS_HOST` | none | TXT `host`, 1–250 bytes |

The bus address is the standard `DBUS_SYSTEM_BUS_ADDRESS` (default `unix:path=/run/dbus/system_bus_socket`).
Discovery runs on Linux only; elsewhere (development on Windows or macOS) it logs one line and does nothing.

## Lifecycle

```mermaid
stateDiagram-v2
    [*] --> Connecting
    Connecting --> WaitingForAvahi: system bus connected
    Connecting --> Backoff: error (WARN)
    WaitingForAvahi --> Publishing: Avahi on the bus and RUNNING
    Publishing --> Established: group ESTABLISHED (INFO)
    Publishing --> Renaming: AddService → CollisionError (same host)
    Publishing --> Renaming: group COLLISION (another host)
    Established --> Renaming: group COLLISION (another host)
    Renaming --> Publishing: GetAlternativeServiceName (WARN),<br/>Reset after a group COLLISION, AddService, Commit
    Publishing --> Backoff: FAILURE (WARN)
    Established --> Backoff: Avahi left the bus or stopped running,<br/>bus connection closed (WARN)
    Backoff --> Connecting: 2 s, doubling up to 60 s
    Established --> [*]: shutdown
```

- **Never blocks startup.** It runs in a background task; the HTTP server starts whatever the bus or Avahi do.
- **Waits for Avahi.** If Avahi isn't on the bus yet, the task logs once and waits for it to appear, without asking
  the bus to start it.
- **Name collisions** are resolved with Avahi's alternative name (`Ghiotta #2`): a clash with another host comes as the
  group's `COLLISION` state, one with another client of the same Avahi as `org.freedesktop.Avahi.CollisionError` from
  `AddService`. The renamed instance keeps that name until it reconnects.
- **Withdrawn when the process exits, however it exits.** The bus connection closes and avahi-daemon frees the
  vanished client's entries and sends goodbye packets: clients stop seeing the server at once, after a clean stop or
  a `kill -9` alike. There is no explicit withdrawal on shutdown: the runtime can stop before it completes, and the
  connection closing does the same.
- **The backoff resets** once the service is established again.

## Host requirements

| Requirement | Why | How |
|---|---|---|
| avahi-daemon running | it publishes the service | Raspberry Pi OS and Debian: `apt install avahi-daemon` (usually installed and enabled). Arch: `systemctl enable --now avahi-daemon`. |
| The system bus socket mounted | the container talks to the host's D-Bus | `/run/dbus/system_bus_socket:/run/dbus/system_bus_socket` |
| A non-root user in the container | root in the container is root on the host's system bus | the image runs as `65534:65534`; Avahi's default policy lets any user publish |
| One mDNS responder | two responders on 5353 make mDNS unreliable | if systemd-resolved runs with `MulticastDNS=yes`, set it to `no` (or `resolve`) |
| Optional: `allow-interfaces=<LAN interface>` in `avahi-daemon.conf` | keeps the service off Docker networks and VPNs | e.g. `allow-interfaces=eth0` |

AppArmor (Ubuntu, some Debian-based systems) and SELinux (Fedora, RHEL) may block the container's D-Bus calls. The
standard Raspberry Pi OS kernel has AppArmor off (checked on Raspberry Pi OS 13, kernel 6.18 `rpi-v8`, Avahi 0.8), so
nothing is needed there. On other hosts check the log for `Can't advertise over mDNS through Avahi` after deploying;
if it's denied, allow `dbus send` to `org.freedesktop.Avahi` in the container's AppArmor profile or SELinux policy, or
turn discovery off.

Without Avahi, or where the socket can't be mounted, set `GHIOTTA_MDNS_ENABLED=false`, or the log gets a warning at
every retry (up to once a minute).

## Browsing from a client

| Platform | API | Notes |
|---|---|---|
| Android | `NsdManager.discoverServices("_ghiotta._tcp", …)` then `resolveService` | TXT through `NsdServiceInfo.attributes` |
| iOS / macOS | `NWBrowser(for: .bonjourWithTXTRecord(type: "_ghiotta._tcp", domain: nil))` | `Info.plist`: `NSBonjourServices` = `_ghiotta._tcp`, and `NSLocalNetworkUsageDescription` |
| Linux | `avahi-browse -rt _ghiotta._tcp` | for checks |
| Windows | `dns-sd -B _ghiotta._tcp` (Bonjour SDK) | for checks |
| Browsers | not possible | web pages can't browse mDNS |

## Code

| Path | What |
|---|---|
| `src/discovery/mod.rs` | `spawn` (settings, TXT), the retry loop, the session state machine, renaming on a collision |
| `src/discovery/avahi.rs` | zbus proxies for `org.freedesktop.Avahi.Server` and `org.freedesktop.Avahi.EntryGroup`, `ServerState` and `GroupState` |
