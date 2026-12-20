# Glossary

[← Index](README.md)

| Term | Meaning |
|---|---|
| **AcceptedCommandList** | Global attribute 0xFFF9 of every cluster: the command ids the endpoint accepts. ghiotta-server's main capability source. |
| **Action** | A high-level operation on a device in API units (`set_brightness`, `open`…). `ActionKind` is its name without values. |
| **Admin** | An authorized device with `admin: true`; may manage authorized devices, names, presets and nodes. |
| **Aggregator** | Device type 0x000E: a bridge's root endpoint whose `PartsList` lists the bridged devices. |
| **Attestation** | Commissioning step verifying the device is certified (DAC/PAI/PAA). Test devices need matterjs-server's `--enable-test-net-dcl`. |
| **Attribute path** | `endpoint/cluster/attribute` in decimal, e.g. `1/6/0`. |
| **Authorized device** | A client (phone, panel) registered with a UUID token. |
| **Avahi** | The Linux mDNS/DNS-SD daemon (avahi-daemon); ghiotta-server publishes its service through it over D-Bus. |
| **BLE** | Bluetooth Low Energy: how new Wi-Fi and Thread devices are commissioned. |
| **Border router** | Device connecting a Thread mesh to the IP network. |
| **Bridge** | A Matter node exposing non-Matter devices as endpoints (Aggregator + Bridged Node). |
| **CASE / PASE** | Matter session establishment: PASE with the setup code during commissioning, CASE with certificates afterwards. |
| **Change feed** | The hub's stream of `DeviceUpdate`s, served as SSE. |
| **CIE x/y** | Colour coordinates in the CIE 1931 space; Matter stores them × 65536. |
| **Cluster** | A group of attributes, commands and events with one purpose (OnOff, LevelControl…), identified by a 32-bit id. |
| **Commissioning** | Adding a device to a fabric: discovery, PASE, attestation, credentials, CASE, interview. |
| **Conformance** | Whether a cluster element is mandatory (M), optional (O), feature-dependent (e.g. LT) or disallowed (X). |
| **D-Bus** | Linux IPC bus; the *system bus* socket (`/run/dbus/system_bus_socket`) is how ghiotta-server reaches Avahi. |
| **Device** | In ghiotta-server: one endpoint of a supported kind, id `node:endpoint`. |
| **Device hub** | `devices/hub.rs`: the task and state that keep every device current and publish changes. |
| **Device type** | A label on an endpoint (Descriptor `DeviceTypeList`) promising a set of clusters, e.g. Dimmable Light 0x0101. |
| **Dirty set** | Nodes whose devices must be re-projected at the next flush. |
| **DNS-SD** | DNS-based service discovery: a service type (`_ghiotta._tcp`), instance names, SRV (host, port) and TXT records. |
| **Endpoint** | A numbered function of a node; endpoint 0 is the node itself. |
| **Epoch** | ghiotta-server's id of the current WebSocket connection, 0 while disconnected; stale frames are dropped. |
| **ExecuteIfOff** | LevelControl/ColorControl option bit making a command apply while the light is off. |
| **Fabric** | A Matter administrative domain: the controller and the nodes it commissioned share its credentials. |
| **FeatureMap** | Global attribute 0xFFFC: bitmap of the cluster's optional features. |
| **Flush** | The hub re-projecting dirty nodes and publishing real changes, 75 ms after the first change. |
| **Freeze** | Capturing a device's current state into a `PresetState`. |
| **ICD** | Intermittently Connected Device ("sleepy"), typically battery Thread sensors. |
| **Interview** | matterjs-server reading a node's whole structure and attributes after commissioning. |
| **Kind** | ghiotta-server's device category: `light`, `relay`, `cover`, `thermostat`, `fan`, `sensor`. |
| **Lagged** | A broadcast receiver that fell more than its capacity behind; it resynchronises from a snapshot. |
| **Lighting (LT)** | OnOff/LevelControl feature mandatory on light, plug and mounted-control device types; brings `StartUpOnOff`, `OnTime`, `onWithTimedOff`. |
| **Manual pairing code** | 11 or 21 digits printed on a device or shown by another controller. |
| **matterjs-server** | The open-source Matter controller server (matter.js) ghiotta-server talks to over WebSocket. |
| **mDNS** | Multicast DNS on UDP 5353: name and service lookups on the local link without a DNS server. |
| **Mireds** | Micro reciprocal degrees: 1 000 000 / kelvin. More mireds = warmer. |
| **Node** | One commissioned Matter device, `node_id` (u64). |
| **Node cache** | ghiotta-server's in-memory copy of every node, kept current by events. |
| **Preset** | A named, frozen set of device states that can be applied at once. |
| **Problem details** | RFC 9457 `application/problem+json` error body. |
| **Projection** | The pure function from a Matter node to its `DeviceState`s. |
| **QR payload** | `MT:…` string encoded in a device's QR code: vendor, product, discriminator, passcode, discovery capabilities. |
| **Reachable** | Bridged Device Basic Information attribute (57/17): whether a bridged device can be reached. |
| **Resync** | Replacing the whole node cache with `start_listening`'s result after a (re)connect. |
| **Revocation** | Ending the event streams of an authorized device that was disabled or deleted. |
| **Schema version** | matterjs-server's WebSocket API version (15 for 1.6.1); ghiotta-server accepts 11–15. |
| **`seq`** | Monotonic counter of published updates (node cache and hub each have one). Snapshots carry the `seq` they include. |
| **Server id** | `GHIOTTA_SERVER_ID`: a UUID set once per installation and advertised as TXT `id` so clients recognize the server. |
| **Setup PIN** | 8-digit passcode; commissions a device already on the IP network. |
| **SSE** | Server-sent events: one-way HTTP streaming (`text/event-stream`). |
| **Thread** | Low-power IPv6 mesh network (802.15.4) used by many Matter devices. |
