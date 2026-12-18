use aide::axum::ApiRouter;
use axum::Json;
use axum::extract::State;
use axum_typed_routing::{TypedApiRouter, api_route};
use http::StatusCode;

use crate::devices::{Action, DeviceId, DeviceState, Devices};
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

// 202 once the device has accepted the command; the new state shows in
// `GET /devices` (and the event stream) when the device reports it.
#[api_route(POST "/{id}/actions" with AppState { responses: { 202: () } })]
pub async fn perform_device_action(
    id: DeviceId,
    _: TokenSession<AuthorizedDeviceToken>,
    State(devices): State<Devices>,
    Json(action): Json<Action>,
) -> ApiResult<StatusCode> {
    devices.perform(id, action).await?;
    Ok(StatusCode::ACCEPTED)
}

pub fn router() -> ApiRouter<AppState> {
    ApiRouter::new()
        .typed_api_route(get_devices)
        .typed_api_route(get_device)
        .typed_api_route(perform_device_action)
}
