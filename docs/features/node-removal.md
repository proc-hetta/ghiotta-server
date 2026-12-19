# Node removal

[← Features](README.md) · algorithm: [Commissioning and removal](../algorithms/commissioning-and-removal.md)

`DELETE /api/v1/matter/nodes/{node_id}` (admin) decommissions a node: matterjs-server removes our fabric from it,
and ghiotta-server forgets what it stored about it.

| Step | Effect |
|---|---|
| `remove_node` to matterjs-server (normal request timeout) | the device leaves the fabric; matterjs-server emits `node_removed` |
| `forget_node`, one transaction | deletes the node's names, deletes its `preset_devices` rows, deletes the presets those deletions left empty |
| hub | drops the names; publishes `preset` (changed) or `preset_removed` (emptied) events; the projection publishes `removed` for each device |

Outcomes:

| matterjs-server | Rows deleted | Response |
|---|---|---|
| removed the node | any | 204 |
| `NodeNotExists` (unknown node) | > 0 | 204: a previous removal whose cleanup failed is completed |
| `NodeNotExists` | 0 | 404 |
| other failure (offline device, timeout…) | — | 502 / 503 / 504; nothing is deleted |

`forget_node` is **idempotent**: matterjs-server's own `node_removed` event triggers it a second time and finds
nothing left.

## Removals made outside the API

A node removed from matterjs-server's dashboard or another client also emits `node_removed`; the removal watcher
forgets it the same way.

Removals that happen **while ghiotta-server is disconnected**, or in updates it fell behind on, are **not** acted on:
after every resync (and lag) the watcher only **logs a warning** listing nodes that still have names or preset entries
but that matterjs-server doesn't know:

```text
WARN matterjs-server doesn't know nodes 7, 9, which still have names or presets;
     if they were removed, forget them with DELETE /api/v1/matter/nodes/{node_id}
```

Deleting automatically would wipe every name and preset the first time ghiotta-server connects to a matterjs-server
started with empty or different storage. The `DELETE` route works for such nodes (the `NodeNotExists` row above).
