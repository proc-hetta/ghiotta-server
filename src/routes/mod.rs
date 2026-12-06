use aide::axum::ApiRouter;

use crate::AppState;

mod authorized_devices;

pub fn router() -> ApiRouter<AppState> {
    ApiRouter::new()
        .nest("/authorized-devices", authorized_devices::router())
}
