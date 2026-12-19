use axum::extract::FromRef;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use crate::config::AppConfig;
use crate::db::PgPool;
use crate::devices::Devices;
use crate::matter::MatterClient;

#[derive(Clone, FromRef)]
pub struct AppState {
    pub config: AppConfig,
    pub db_pool: PgPool,
    pub matter: MatterClient,
    pub devices: Devices,
    pub shutdown: CancellationToken,
    pub revocations: Revocations,
}

// Announces authorized devices that lost access (disabled or deleted), so
// their open event streams can end.
#[derive(Clone)]
pub struct Revocations(broadcast::Sender<i32>);

impl Default for Revocations {
    fn default() -> Self {
        Self(broadcast::Sender::new(16))
    }
}

impl Revocations {
    pub fn revoke(&self, authorized_device_id: i32) {
        // No receivers: no stream to end.
        let _ = self.0.send(authorized_device_id);
    }

    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<i32> {
        self.0.subscribe()
    }
}
