# Commissioning

[← Features](README.md) · algorithm: [Commissioning and removal](../algorithms/commissioning-and-removal.md)

`POST /api/v1/matter/commission` (admin) adds a device to the fabric. One endpoint covers what matterjs-server's
dashboard splits into three dialogs (device already on the network, Wi-Fi, Thread): **the shape of the code decides
the mode**.

```json
{
  "code": "MT:Y.K9042C00KA0648G00",
  "name": "Kitchen",
  "wifi": {"ssid": "home", "password": "secret"},
  "thread_dataset": "0e080000000000010000…",
  "ip_address": "192.168.1.40"
}
```

| Field | Required | Meaning |
|---|---|---|
| `code` | yes | QR payload, manual pairing code or setup PIN (below) |
| `name` | no | 1–60 chars; one device gets it as is, several get `name 1`, `name 2`, … in endpoint order |
| `wifi` | no | stored in matterjs-server with `set_wifi_credentials` before commissioning (kept for later BLE commissioning too) |
| `thread_dataset` | no | active operational dataset as hex (e.g. `ot-ctl dataset active -x`), stored with `set_thread_dataset` |
| `ip_address` | no | only with a setup PIN: skips discovery |

## Code shapes

| Code | Example | Sent to matterjs-server |
|---|---|---|
| QR payload | `MT:Y.K9042C00KA0648G00` | `parse_onboarding_payload` (local, no device contacted), then `commission_with_code` with `network_only: true` unless a payload advertises BLE (bit 1 of `discovery_capabilities`) |
| manual code, 11 or 21 digits (dashes and spaces ignored) | `3497-0112-332` | `commission_with_code`, `network_only: false`: BLE (when the server has it) and the IP network; also another controller's "share" code |
| setup PIN, 8 digits | `20202021` | `commission_on_network`, at `ip_address` if given |
| anything else, or a PIN the specification forbids (`00000000`, `11111111` … `99999999`, `12345678`, `87654321`) | | **422**, no device contacted |

`ip_address` with anything but a setup PIN is also 422.

## Timing

matterjs-server looks for the device for up to `GHIOTTA_MATTER_COMMISSION_TIMEOUT` (default 5 min, sent as
`discovery_timeout_s`). The request waits that **plus 60 s** for pairing and the interview. The database connection is
taken only after commissioning, so slow commissionings don't hold the pool.

## Response

**201** with the new node and its devices:

```json
{
  "node_id": 12,
  "devices": [
    {"id": "12:1", "name": "Kitchen 1", "kind": "relay", "online": true, "on": false, "actions": ["on","off","toggle"]},
    {"id": "12:2", "name": "Kitchen 2", "kind": "relay", "online": true, "on": false, "actions": ["on","off","toggle"]}
  ],
  "name_conflict": false
}
```

- Names depend on the endpoints, known only after commissioning, so they are saved afterwards and the `UNIQUE`
  constraint is the only check. A taken name still returns **201**, with unnamed devices and
  `name_conflict: true`; rename them with `PUT /devices/{id}/name`. Any other failure to save names only logs a
  warning: the device is commissioned either way.
- The new node reaches the event stream through matterjs-server's `node_added` before its names are saved, so it shows
  once unnamed and then named.

## Failures

| matterjs-server `reason` | Meaning | HTTP |
|---|---|---|
| `not-discovered` | no device answered with this code | 404 |
| `passcode-mismatch` | wrong code | 422 |
| `invalid-payload` | malformed QR / manual code | 422 |
| `attestation-rejected` | device not certified (or test device without `--enable-test-net-dcl`) | 422 |
| `timeout` | | 504 |
| other / no reason | | by `error_code` and device status, usually 502 |

## Thread and Wi-Fi checklist

```mermaid
flowchart TD
    t{"Transport?"} -->|"already on the IP network<br/>(Ethernet, Wi-Fi joined, or shared<br/>from another controller)"| ip["code only<br/>(PIN, manual code or QR)"]
    t -->|"new Wi-Fi device"| wifi["matterjs-server needs BLE<br/>+ wifi credentials"]
    t -->|"new Thread device"| thread["matterjs-server needs BLE<br/>+ thread_dataset<br/>+ a border router on the LAN"]
    wifi --> code["QR or manual code"]
    thread --> code
```
