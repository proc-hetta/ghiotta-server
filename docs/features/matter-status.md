# Matter status

[← Features](README.md)

`GET /api/v1/matter/status` (admin) reports the connection to matterjs-server. It is served from the connection
task's `watch` channel: it never calls the server, so it answers instantly even when matterjs-server is down.

```json
{
  "state": "connected",
  "reason": null,
  "server": {
    "schema_version": 15,
    "min_supported_schema_version": 11,
    "sdk_version": "1.6.1",
    "fabric_id": "0000000000000001",
    "compressed_fabric_id": "8F3A0C9E1B2D4F60",
    "wifi_credentials_set": true,
    "thread_credentials_set": false,
    "bluetooth_enabled": true
  }
}
```

| `state` | `reason` | `server` | Meaning |
|---|---|---|---|
| `connecting` | `null` | `null` | a connection attempt is in progress |
| `connected` | `null` | set | handshake done; requests and events flow |
| `disconnected` | why the last attempt failed | `null` | waiting to retry (1 s → 30 s backoff) |
| `incompatible` | `null` | set | the server's schema isn't supported; retried every 30 s |

- `fabric_id` and `compressed_fabric_id` are **16-digit hex strings**: JSON numbers above 2^53 lose precision in
  JavaScript clients.
- The server is compatible when `schema_version >= 11` and `min_supported_schema_version <= 15`.
- `server` is updated by `server_info_updated` events too (e.g. after credentials are set).

Clients that aren't admins learn about the connection from the event stream: `snapshot.connected` and `connection`
events, and every device's `online`.
