// Handlers that don't await anything are still async: `#[api_route]`
// requires it.
#![expect(clippy::unused_async)]

use aide::axum::ApiRouter;

use crate::state::AppState;

mod authorized_devices;
mod devices;
mod matter;
mod presets;

// Device and preset names.
const NAME_MAX_LEN: u64 = 64;
// Room for the " N" suffix commissioning adds when a node has several
// devices.
const COMMISSION_NAME_MAX_LEN: u64 = NAME_MAX_LEN - 4;

pub fn router() -> ApiRouter<AppState> {
    ApiRouter::new()
        .nest("/authorized-devices", authorized_devices::router())
        .nest("/devices", devices::router())
        .nest("/matter", matter::router())
        .nest("/presets", presets::router())
}
