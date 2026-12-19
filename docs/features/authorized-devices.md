# Authorized devices

[← Features](README.md) · see also: [Security](../architecture/security.md)

An authorized device is a client (phone, tablet, wall panel) allowed to use the API. It identifies itself with a
UUID token it generates and registers once.

```json
{"id": 4, "name": "Kitchen panel", "admin": false, "enabled": true}
```

| Endpoint | Auth | Notes |
|---|---|---|
| `GET /authorized-devices` | admin | every device |
| `POST /authorized-devices` | admin | body `{name (5–30), admin, token (UUID)}`; **201** + `Location`; 409 if the name or token is taken |
| `GET /authorized-devices/{id}` | admin | 404 if unknown |
| `PATCH /authorized-devices/{id}` | admin | body `{name?, admin?, enabled?}`; an empty body returns the row unchanged; 422 if no enabled admin would remain |
| `DELETE /authorized-devices/{id}` | admin | 204; 404 if unknown; 422 if it is the last enabled admin |
| `GET /authorized-devices/self` | any | the caller's own row: a cheap token check for clients |

## Registration flow

```mermaid
sequenceDiagram
    autonumber
    participant P as New panel
    participant A as Admin app
    participant API as ghiotta-server

    P->>P: generate token = UUIDv4, store it
    P-->>A: show token (QR code)
    A->>API: POST /authorized-devices {"name":"Kitchen panel","admin":false,"token":"…"}
    API->>API: store SHA-256(token)
    API-->>A: 201 {"id":4,…}
    P->>API: GET /authorized-devices/self (Bearer token)
    API-->>P: 200 {"id":4,"name":"Kitchen panel",…}
```

## Disabling and deleting

Setting `enabled: false` or deleting a device:

- makes its token answer 401 on the next request;
- ends every event stream it has open (see [Security § Revocation](../architecture/security.md#revocation-of-open-streams));
- is refused with 422 if it would leave no enabled admin (demoting with `admin: false` too).
