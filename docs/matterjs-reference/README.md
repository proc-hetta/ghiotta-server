# matterjs-server reference

[← Index](../README.md)

The Markdown edition of the engineering reference `docs/matter-reference/Matter-matterjs-server-Reference.pdf`: the
matterjs-server WebSocket API, device types, and every attribute, command, event and data type of the 30 most common
clusters, plus recipes and integration notes.

| Edition | Target | Data model |
|---|---|---|
| 8 December 2026 | matterjs-server **1.6.1** (WebSocket schema 15) | `@matter/model` **0.18.1** (the version matterjs-server 1.6.1 pins) |

| Page | Content |
|---|---|
| [Wire protocol](wire-protocol.md) | Connection, request/response/event frames, the node object, value encoding, global attributes |
| [WebSocket API](websocket-api.md) | Every command with its arguments, every event, server error codes, Matter status codes, and how ghiotta-server maps them |
| [Device types](device-types.md) | Common device types with their required clusters, ghiotta-server's `kind` for each, typical compositions, all 91 types |
| [Clusters](clusters/README.md) | 30 clusters: features, attributes, commands, responses, events, enums, bitmaps, structs |
| [Recipes](recipes.md) | Raw frames for common tasks (relay on, dimming, colour, covers, thermostat, locks, metering) |
| [Integration notes](integration-notes.md) | Capability detection, polling, 64-bit numbers, value encoding, Thread, multiple clients, groups; corrections to earlier editions |

## The mental model

Most confusion comes from mixing four layers. You **never** drive a "device type": you send **commands** to
**clusters** on **endpoints** of a **node**.

```mermaid
flowchart TD
    node["<b>Node</b><br/>one commissioned device<br/>node_id 1, 2, 3… (assigned by the server)"]
    ep0["<b>Endpoint 0</b><br/>the device itself: utility clusters<br/>(BasicInformation, network, OTA…)"]
    ep1["<b>Endpoint 1..n</b><br/>functions, e.g. relay channel 1"]
    dt["<b>Device type(s)</b><br/>a label on the endpoint (ep/29/0)<br/>promising a set of clusters<br/>e.g. Dimmable Light 0x0101"]
    cl["<b>Cluster</b><br/>what you actually control<br/>OnOff 6, LevelControl 8, ColorControl 768…"]
    at["<b>Attributes</b><br/>state, sometimes writable<br/>path ep/cluster/attr, e.g. 1/6/0"]
    cm["<b>Commands</b><br/>actions: device_command<br/>command_name + payload"]
    ev["<b>Events</b><br/>things that happened: node_event<br/>(button press, lock forced…)"]
    node --> ep0
    node --> ep1
    ep1 -.->|"labelled by"| dt
    ep1 --> cl
    cl --> at
    cl --> cm
    cl --> ev
```

Three common shapes:

| Product | Shape |
|---|---|
| Relay with 4 channels | one node; endpoints 1–4, each an On/Off Plug-in Unit (0x010A), On/Off Light (0x0100) or Mounted On/Off Control (0x010F) with its own OnOff cluster; metering, if any, on an extra Electrical Sensor endpoint (0x0510) |
| Smart bulb | one node, usually endpoint 1: OnOff (power) + LevelControl (brightness) + ColorControl (hue/sat, xy, colour temperature): three clusters, three independent concerns |
| Bridge (hub) | one node; an Aggregator endpoint (0x000E) whose PartsList holds one endpoint per bridged device, each tagged Bridged Node (0x0013) with its own Reachable flag (`57/17`) |

- **Wi-Fi, Ethernet or Thread makes no difference to the API.** The transport matters only for commissioning
  (credentials, BLE) and latency (sleepy Thread devices).
- matterjs-server keeps a live subscription to every node: its node data is always current. Read it; don't poll.

## How ghiotta-server uses matterjs-server

```mermaid
flowchart LR
    subgraph used["Used"]
        sl["start_listening<br/>every (re)connect"]
        dc["device_command<br/>actions"]
        wa["write_attribute<br/>setpoints, modes, StartUpOnOff"]
        cwc["commission_with_code<br/>commission_on_network<br/>parse_onboarding_payload"]
        cred["set_wifi_credentials<br/>set_thread_dataset"]
        rm["remove_node"]
    end
    subgraph notused["Not needed"]
        gn["get_nodes / get_node<br/>(the cache has them)"]
        sub["subscribe / unsubscribe<br/>(auto-subscription is on)"]
        ra["read_attribute<br/>(events keep the cache current)"]
        bdc["batched_device_commands"]
        misc["diagnostics, log levels, OTA,<br/>ICD, camera, import_test_node"]
    end
```

## Regenerating

The cluster, device-type, WebSocket, recipe and integration-note pages are generated from the same sources as the PDF
(`docs/matter-reference/data/matter.json` and the curated tables in `docs/matter-reference/build/build.py`). When the
PDF is updated for a new matterjs-server release (see `docs/matter-reference/README.md`), regenerate these pages from
the same sources instead of editing them by hand:

```bash
python -I docs/matter-reference/build/markdown.py docs/matter-reference docs/matterjs-reference
```

`README.md` (this page) and `wire-protocol.md` are hand-written.
