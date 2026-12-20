# Features

[← Index](../README.md) · [HTTP API reference](http-api.md)

```mermaid
mindmap
  root((ghiotta-server))
    Devices
      Lights
      Relays and plugs
      Covers
      Thermostats and air conditioners
      Fans
      Sensors
      Names per endpoint
      Online and bridge reachability
    Actions
      On, off, toggle, on for N s
      Brightness, colour temperature, HS, XY
      Identify and effects
      Cover position and tilt
      Thermostat mode, setpoints, fan mode
      Power-on behaviour
    Real time
      SSE snapshot then updates
      75 ms batching, full states
      Resnapshot on lag
      Ends on revocation and shutdown
    Presets
      Freeze current state
      Apply to every device at once
      Per-device results
    Matter administration
      Commission by QR, manual code or PIN
      Wi-Fi and Thread credentials
      Remove nodes, external removals
      Server status
    Discovery
      mDNS through the host's Avahi
      Server id in TXT
      Renamed on collision
    Access
      Authorized devices with UUID tokens
      Admin role
      Last-admin guard
```

| Feature | Page | Endpoints |
|---|---|---|
| Domain devices from Matter endpoints | [Devices](devices.md) | `GET /devices`, `GET /devices/{id}`, `PUT /devices/{id}/name` |
| High-level actions | [Actions](actions.md) | `POST /devices/{id}/actions` |
| Real-time change feed | [Event stream](event-stream.md) | `GET /devices/events` |
| Saved scenes | [Presets](presets.md) | `GET/POST /presets`, `GET/PATCH/DELETE /presets/{id}`, `POST /presets/{id}/apply` |
| Adding devices | [Commissioning](commissioning.md) | `POST /matter/commission` |
| Removing devices | [Node removal](node-removal.md) | `DELETE /matter/nodes/{node_id}` |
| Connection health | [Matter status](matter-status.md) | `GET /matter/status` |
| Access control | [Authorized devices](authorized-devices.md) | `/authorized-devices…` |
| Finding the server on the LAN | [Discovery](discovery.md) | none: mDNS `_ghiotta._tcp` |
