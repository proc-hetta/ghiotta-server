use diesel_async::AsyncConnection;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::db::PgPool;
use crate::devices::Devices;
use crate::errors::ApiResult;
use crate::matter::MatterClient;
use crate::matter::cache::NodeUpdateKind;
use crate::matter::protocol::{MatterEvent, NodeId};
use crate::models::preset::delete_node_from_presets;
use crate::models::smart_device::delete_node_names;
use crate::server::API_PREFIX;

// Forgets a removed node: its names and its devices in the presets, deleting
// the presets left empty, in the database and then the hub. Returns how many
// rows were deleted; doing it again deletes nothing.
pub(crate) async fn forget_node(
    db_pool: &PgPool,
    devices: &Devices,
    node_id: NodeId,
) -> ApiResult<usize> {
    let _lock = devices.lock_presets().await;
    let mut db = db_pool.get().await?;
    let deleted = db
        .transaction(async |db| {
            let names = delete_node_names(db, node_id).await?;
            let entries = delete_node_from_presets(db, node_id).await?;
            Ok::<_, diesel::result::Error>(names + entries)
        })
        .await?;
    devices.forget_node(node_id);
    Ok(deleted)
}

// Forgets the nodes matterjs-server reports removed, also those removed
// without our API (e.g. from its dashboard). Removals while we were
// disconnected, or in updates we fell behind on, are only logged: a
// matterjs-server started with empty or other storage would otherwise lose
// every name and preset.
pub(crate) async fn forget_removed_nodes(
    matter: MatterClient,
    db_pool: PgPool,
    devices: Devices,
    shutdown: CancellationToken,
) {
    let (_, mut updates) = matter.watch();
    // The first resync may have come before the subscription, while the
    // names and presets were loading: its check runs here instead.
    if matter.is_connected() {
        warn_unknown_nodes(&matter, &devices);
    }
    loop {
        let update = tokio::select! {
            () = shutdown.cancelled() => return,
            update = updates.recv() => update,
        };
        match update {
            Ok(update) => match update.kind {
                NodeUpdateKind::Event(MatterEvent::NodeRemoved(node_id)) => {
                    match forget_node(&db_pool, &devices, node_id).await {
                        Ok(0) => {}
                        Ok(_) => info!("Forgot node {node_id}, removed from matterjs-server"),
                        Err(e) => warn!("Couldn't forget removed node {node_id}: {e}"),
                    }
                }
                NodeUpdateKind::Resynced => warn_unknown_nodes(&matter, &devices),
                NodeUpdateKind::Event(_) => {}
            },
            Err(RecvError::Lagged(_)) => warn_unknown_nodes(&matter, &devices),
            Err(RecvError::Closed) => return,
        }
    }
}

// Nodes we keep names or presets for that matterjs-server doesn't know.
fn warn_unknown_nodes(matter: &MatterClient, devices: &Devices) {
    let known = matter.nodes();
    let unknown: Vec<String> = devices
        .remembered_nodes()
        .into_iter()
        .filter(|node_id| !known.contains_key(node_id))
        .map(|node_id| node_id.to_string())
        .collect();
    if !unknown.is_empty() {
        warn!(
            "matterjs-server doesn't know nodes {}, which still have names or presets; \
             if they were removed, forget them with DELETE {API_PREFIX}/matter/nodes/{{node_id}}",
            unknown.join(", ")
        );
    }
}
