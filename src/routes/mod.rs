use aide::axum::ApiRouter;

use crate::AppState;

mod authorized_devices;
mod devices;
mod matter;
mod presets;

pub fn router() -> ApiRouter<AppState> {
    ApiRouter::new()
        .nest("/authorized-devices", authorized_devices::router())
        .nest("/devices", devices::router())
        .nest("/matter", matter::router())
        .nest("/presets", presets::router())
}
