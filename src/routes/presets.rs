use aide::axum::ApiRouter;
use axum::Json;
use axum::extract::State;
use axum::response::NoContent;
use axum_typed_routing::{TypedApiRouter, api_route};
use axum_valid::Valid;
use http::StatusCode;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tracing::warn;
use validator::Validate;

use crate::devices::preset::Preset;
use crate::devices::{DeviceErrorKind, DeviceId, Devices};
use crate::errors::problems;
use crate::extractors::{AdminToken, AuthorizedDeviceToken, PgConnection, TokenSession};
use crate::models::preset::{create_preset, delete_preset, load_preset, update_preset};
use crate::responses::Created;
use crate::routes::NAME_MAX_LEN;
use crate::{API_PREFIX, ApiResult, AppState};

#[api_route(GET "/" with AppState)]
pub async fn get_presets(
    _: TokenSession<AuthorizedDeviceToken>,
    State(devices): State<Devices>,
) -> ApiResult<Json<Vec<Preset>>> {
    Ok(Json(devices.presets()))
}

#[api_route(GET "/{id}" with AppState { transform: |op| problems(op, &[StatusCode::BAD_REQUEST, StatusCode::NOT_FOUND]) })]
pub async fn get_preset(
    id: i32,
    _: TokenSession<AuthorizedDeviceToken>,
    State(devices): State<Devices>,
) -> ApiResult<Json<Preset>> {
    Ok(Json(devices.preset(id)?))
}

#[derive(Clone, Debug, Deserialize, Validate, JsonSchema)]
pub struct NewPreset {
    #[validate(length(min = 1, max = NAME_MAX_LEN))]
    pub name: String,
    // Saved with their current state; they must be online.
    #[validate(length(min = 1))]
    pub devices: Vec<DeviceId>,
}

// 404 for an unknown device, 422 for an offline one, 409 for a taken name.
#[api_route(POST "/" with AppState { transform: |op| problems(op, &[StatusCode::BAD_REQUEST, StatusCode::NOT_FOUND, StatusCode::CONFLICT, StatusCode::UNPROCESSABLE_ENTITY]) })]
pub async fn create(
    _: TokenSession<AdminToken>,
    mut db: PgConnection,
    State(devices): State<Devices>,
    Valid(Json(request)): Valid<Json<NewPreset>>,
) -> ApiResult<Created<Json<Preset>>> {
    let _lock = devices.lock_presets().await;
    let entries = devices.freeze(&request.devices)?;
    let id = create_preset(&mut db, &request.name, &entries).await?;
    let preset = load_preset(&mut db, id).await?;
    devices.set_preset(preset.clone());
    Ok(Created::new(format!("{API_PREFIX}/presets/{id}")).body(Json(preset)))
}

#[derive(Clone, Debug, Deserialize, Validate, JsonSchema)]
pub struct PresetChange {
    #[validate(length(min = 1, max = NAME_MAX_LEN))]
    pub name: Option<String>,
    // Replaces the saved devices with these, saved with their current state.
    #[validate(length(min = 1))]
    pub devices: Option<Vec<DeviceId>>,
}

// 404 for an unknown preset or device, 422 for an offline device, 409 for a
// taken name.
#[api_route(PATCH "/{id}" with AppState { transform: |op| problems(op, &[StatusCode::BAD_REQUEST, StatusCode::NOT_FOUND, StatusCode::CONFLICT, StatusCode::UNPROCESSABLE_ENTITY]) })]
pub async fn change(
    id: i32,
    _: TokenSession<AdminToken>,
    mut db: PgConnection,
    State(devices): State<Devices>,
    Valid(Json(request)): Valid<Json<PresetChange>>,
) -> ApiResult<Json<Preset>> {
    let _lock = devices.lock_presets().await;
    let entries = request
        .devices
        .map(|ids| devices.freeze(&ids))
        .transpose()?;
    update_preset(&mut db, id, request.name.as_deref(), entries.as_deref()).await?;
    let preset = load_preset(&mut db, id).await?;
    devices.set_preset(preset.clone());
    Ok(Json(preset))
}

#[api_route(DELETE "/{id}" with AppState { transform: |op| problems(op, &[StatusCode::BAD_REQUEST, StatusCode::NOT_FOUND]) })]
pub async fn delete(
    id: i32,
    _: TokenSession<AdminToken>,
    mut db: PgConnection,
    State(devices): State<Devices>,
) -> ApiResult<NoContent> {
    let _lock = devices.lock_presets().await;
    delete_preset(&mut db, id).await?;
    devices.remove_preset(id);
    Ok(NoContent)
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct AppliedPreset {
    // One per device of the preset.
    pub results: Vec<DeviceResult>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct DeviceResult {
    pub id: DeviceId,
    // `null` once the device has accepted every command.
    pub error: Option<DeviceFailure>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct DeviceFailure {
    pub kind: DeviceErrorKind,
    pub message: String,
}

// Sends every device its saved state. 200 even if some devices fail: each
// device's outcome is in `results`. The new states follow on the event
// stream.
#[api_route(POST "/{id}/apply" with AppState { transform: |op| problems(op, &[StatusCode::BAD_REQUEST, StatusCode::NOT_FOUND]) })]
pub async fn apply(
    id: i32,
    _: TokenSession<AuthorizedDeviceToken>,
    State(devices): State<Devices>,
) -> ApiResult<Json<AppliedPreset>> {
    let preset = devices.preset(id)?;
    let results = devices
        .apply(&preset)
        .await
        .into_iter()
        .map(|(id, result)| DeviceResult {
            id,
            error: result.err().map(|e| {
                warn!("Preset {}: device {id}: {e}", preset.id);
                DeviceFailure {
                    kind: e.kind(),
                    message: e.to_string(),
                }
            }),
        })
        .collect();
    Ok(Json(AppliedPreset { results }))
}

pub fn router() -> ApiRouter<AppState> {
    ApiRouter::new()
        .typed_api_route(get_presets)
        .typed_api_route(get_preset)
        .typed_api_route(create)
        .typed_api_route(change)
        .typed_api_route(delete)
        .typed_api_route(apply)
}
