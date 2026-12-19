use axum::extract::FromRef;
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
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

    // Resolves once the authorized device `id` loses access, announced from
    // now on. Missed announcements count as a loss: the client reconnects
    // and is checked again.
    pub fn revoked(&self, id: i32) -> impl Future<Output = ()> + Send + use<> {
        let mut revocations = self.subscribe();
        async move {
            loop {
                match revocations.recv().await {
                    Ok(revoked) if revoked != id => {}
                    Ok(_) | Err(RecvError::Lagged(_)) => return,
                    // `AppState` keeps the sender, so this doesn't happen.
                    Err(RecvError::Closed) => std::future::pending().await,
                }
            }
        }
    }
}
