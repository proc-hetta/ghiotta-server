use diesel_async::AsyncConnection;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::devices::Devices;
use crate::matter::MatterClient;
use crate::matter::cache::NodeUpdateKind;
use crate::matter::protocol::{MatterEvent, NodeId};
use crate::models::preset::delete_node_from_presets;
use crate::models::smart_device::delete_node_names;
use crate::{ApiResult, PgPool};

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
// without our API (e.g. from its dashboard). Removals while we are
// disconnected, or in updates we fell behind on, go unnoticed.
pub(crate) async fn forget_removed_nodes(
    matter: MatterClient,
    db_pool: PgPool,
    devices: Devices,
    shutdown: CancellationToken,
) {
    let (_, mut updates) = matter.watch();
    loop {
        let update = tokio::select! {
            () = shutdown.cancelled() => return,
            update = updates.recv() => update,
        };
        match update {
            Ok(update) => {
                if let NodeUpdateKind::Event(MatterEvent::NodeRemoved(node_id)) = update.kind {
                    match forget_node(&db_pool, &devices, node_id).await {
                        Ok(0) => {}
                        Ok(_) => info!("Forgot node {node_id}, removed from matterjs-server"),
                        Err(e) => warn!("Couldn't forget removed node {node_id}: {e}"),
                    }
                }
            }
            Err(RecvError::Lagged(skipped)) => {
                warn!("Missed {skipped} node updates; removed nodes among them aren't forgotten");
            }
            Err(RecvError::Closed) => return,
        }
    }
}
