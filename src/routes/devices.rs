use std::convert::Infallible;
use std::time::Duration;

use aide::NoApi;
use aide::axum::ApiRouter;
use axum::Json;
use axum::extract::State;
use axum::response::sse::{Event, KeepAlive, KeepAliveStream, Sse};
use axum_typed_routing::{TypedApiRouter, api_route};
use axum_valid::Valid;
use futures::StreamExt;
use futures::stream::BoxStream;
use http::StatusCode;
use http::header::HeaderName;
use schemars::JsonSchema;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;
use validator::Validate;

use crate::db::device_names::{DeviceNameRow, save_names};
use crate::devices::Devices;
use crate::devices::event_stream::device_events;
use crate::errors::ApiResult;
use crate::extractors::{AdminToken, AuthorizedDeviceToken, PgConnection, TokenSession};
use crate::models::action::Action;
use crate::models::device::{DeviceId, DeviceState};
use crate::openapi::{BODY, BY_ID, HUB_STOPPED, MATTER, TAKEN, document_event_stream, problems};
use crate::routes::NAME_MAX_LEN;
use crate::state::{AppState, Revocations};

#[api_route(GET "/" with AppState)]
pub async fn get_devices(
    _: TokenSession<AuthorizedDeviceToken>,
    State(devices): State<Devices>,
) -> ApiResult<Json<Vec<DeviceState>>> {
    Ok(Json(devices.all()))
}

#[api_route(GET "/{id}" with AppState { transform: |op| problems(op, &[BY_ID]) })]
pub async fn get_device(
    id: DeviceId,
    _: TokenSession<AuthorizedDeviceToken>,
    State(devices): State<Devices>,
) -> ApiResult<Json<DeviceState>> {
    Ok(Json(devices.get(id)?))
}

// 202 once the device has accepted the command; the new state shows in
// `GET /devices` (and the event stream) when the device reports it.
#[api_route(POST "/{id}/actions" with AppState { responses: { 202: () }, transform: |op| problems(op, &[BY_ID, BODY, MATTER]) })]
pub async fn perform_device_action(
    id: DeviceId,
    _: TokenSession<AuthorizedDeviceToken>,
    State(devices): State<Devices>,
    Json(action): Json<Action>,
) -> ApiResult<StatusCode> {
    devices.perform(id, action).await?;
    Ok(StatusCode::ACCEPTED)
}

#[derive(Clone, Debug, Deserialize, Validate, JsonSchema)]
pub struct DeviceName {
    #[validate(length(min = 1, max = NAME_MAX_LEN))]
    pub name: String,
}

#[api_route(PUT "/{id}/name" with AppState { transform: |op| problems(op, &[BY_ID, BODY, TAKEN]) })]
pub async fn rename_device(
    id: DeviceId,
    _: TokenSession<AdminToken>,
    mut db: PgConnection,
    State(devices): State<Devices>,
    Valid(Json(DeviceName { name })): Valid<Json<DeviceName>>,
) -> ApiResult<Json<DeviceState>> {
    devices.get(id)?;
    save_names(&mut db, &[DeviceNameRow::new(id, name.clone())]).await?;
    devices.set_names([(id, name)]);
    Ok(Json(devices.get(id)?))
}

const KEEP_ALIVE: Duration = Duration::from_secs(15);

type EventStream = Sse<KeepAliveStream<BoxStream<'static, Result<Event, Infallible>>>>;

// A snapshot, then every change, as server-sent events. Ends on shutdown, if
// the device hub stops, or once the caller's authorized device loses access.
#[api_route(GET "/events" with AppState { transform: |op| problems(document_event_stream(op), &[HUB_STOPPED]) })]
pub async fn get_device_events(
    TokenSession(token): TokenSession<AuthorizedDeviceToken>,
    State(devices): State<Devices>,
    State(shutdown): State<CancellationToken>,
    State(revocations): State<Revocations>,
) -> ApiResult<NoApi<([(HeaderName, &'static str); 1], EventStream)>> {
    let revoked = revocations.revoked(token.authorized_device.id);
    let first = devices.watch()?;
    let events = device_events(devices, first)
        .map(|event| Ok(event.into_sse()))
        .take_until(shutdown.cancelled_owned())
        .take_until(revoked)
        .boxed();
    // Proxies like nginx would otherwise buffer the stream.
    let no_buffering = [(HeaderName::from_static("x-accel-buffering"), "no")];
    Ok(NoApi((
        no_buffering,
        Sse::new(events).keep_alive(KeepAlive::new().interval(KEEP_ALIVE)),
    )))
}

pub fn router() -> ApiRouter<AppState> {
    ApiRouter::new()
        .typed_api_route(get_devices)
        .typed_api_route(get_device_events)
        .typed_api_route(get_device)
        .typed_api_route(perform_device_action)
        .typed_api_route(rename_device)
}
