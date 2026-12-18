use aide::axum::ApiRouter;
use axum::Json;
use axum::extract::State;
use axum_typed_routing::{TypedApiRouter, api_route};

use crate::devices::{DeviceId, DeviceState, Devices};
use crate::extractors::{AuthorizedDeviceToken, TokenSession};
use crate::{ApiResult, AppState};

#[api_route(GET "/" with AppState)]
#[expect(
    clippy::unused_async,
    reason = "#[api_route] requires an async handler"
)]
pub async fn get_devices(
    _: TokenSession<AuthorizedDeviceToken>,
    State(devices): State<Devices>,
) -> ApiResult<Json<Vec<DeviceState>>> {
    Ok(Json(devices.all()))
}

#[api_route(GET "/{id}" with AppState)]
#[expect(
    clippy::unused_async,
    reason = "#[api_route] requires an async handler"
)]
pub async fn get_device(
    id: DeviceId,
    _: TokenSession<AuthorizedDeviceToken>,
    State(devices): State<Devices>,
) -> ApiResult<Json<DeviceState>> {
    Ok(Json(devices.get(id)?))
}

pub fn router() -> ApiRouter<AppState> {
    ApiRouter::new()
        .typed_api_route(get_devices)
        .typed_api_route(get_device)
}
