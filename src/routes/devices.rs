use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use aide::NoApi;
use aide::axum::ApiRouter;
use aide::transform::TransformOperation;
use async_stream::stream;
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
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;
use tracing::error;
use validator::Validate;

use crate::devices::{Action, DeviceId, DeviceSnapshot, DeviceState, DeviceUpdate, Devices};
use crate::errors::problems;
use crate::extractors::{AdminToken, AuthorizedDeviceToken, PgConnection, TokenSession};
use crate::models::smart_device::{SmartDevice, save_names};
use crate::routes::NAME_MAX_LEN;
use crate::{ApiResult, AppState, Revocations};

#[api_route(GET "/" with AppState)]
pub async fn get_devices(
    _: TokenSession<AuthorizedDeviceToken>,
    State(devices): State<Devices>,
) -> ApiResult<Json<Vec<DeviceState>>> {
    Ok(Json(devices.all()))
}

#[api_route(GET "/{id}" with AppState { transform: |op| problems(op, &[StatusCode::BAD_REQUEST, StatusCode::NOT_FOUND]) })]
pub async fn get_device(
    id: DeviceId,
    _: TokenSession<AuthorizedDeviceToken>,
    State(devices): State<Devices>,
) -> ApiResult<Json<DeviceState>> {
    Ok(Json(devices.get(id)?))
}

// 202 once the device has accepted the command; the new state shows in
// `GET /devices` (and the event stream) when the device reports it.
#[api_route(POST "/{id}/actions" with AppState { responses: { 202: () }, transform: |op| problems(op, &[StatusCode::BAD_REQUEST, StatusCode::NOT_FOUND, StatusCode::UNPROCESSABLE_ENTITY, StatusCode::BAD_GATEWAY, StatusCode::SERVICE_UNAVAILABLE, StatusCode::GATEWAY_TIMEOUT]) })]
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

#[api_route(PUT "/{id}/name" with AppState { transform: |op| problems(op, &[StatusCode::BAD_REQUEST, StatusCode::NOT_FOUND, StatusCode::CONFLICT, StatusCode::UNPROCESSABLE_ENTITY]) })]
pub async fn rename_device(
    id: DeviceId,
    _: TokenSession<AdminToken>,
    mut db: PgConnection,
    State(devices): State<Devices>,
    Valid(Json(DeviceName { name })): Valid<Json<DeviceName>>,
) -> ApiResult<Json<DeviceState>> {
    devices.get(id)?;
    save_names(&mut db, &[SmartDevice::new(id, name.clone())]).await?;
    devices.set_names([(id, Some(name))]);
    Ok(Json(devices.get(id)?))
}

// The `data` of each event; the SSE event name says which one it is.
#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
pub enum DeviceEvent {
    // `event: snapshot`: every device and preset. The first event, and again
    // after a client fell behind.
    Snapshot(DeviceSnapshot),
    // `event: device`, `removed`, `connection`, `preset` or `preset_removed`.
    Update(Arc<DeviceUpdate>),
}

impl DeviceEvent {
    fn into_sse(self) -> Event {
        let (name, seq) = match &self {
            Self::Snapshot(snapshot) => ("snapshot", snapshot.seq),
            Self::Update(update) => (<&str>::from(&update.kind), update.seq),
        };
        let event = Event::default().event(name).id(seq.to_string());
        match serde_json::to_string(&self) {
            Ok(data) => event.data(data),
            Err(e) => {
                error!("Can't serialize a device event: {e}");
                event.comment("serialization error")
            }
        }
    }
}

const KEEP_ALIVE: Duration = Duration::from_secs(15);

type EventStream = Sse<KeepAliveStream<BoxStream<'static, Result<Event, Infallible>>>>;

// A snapshot, then every change, as server-sent events. Ends on shutdown, if
// the device hub stops, or once the caller's authorized device loses access.
#[api_route(GET "/events" with AppState { transform: |op| problems(document_event_stream(op), &[StatusCode::SERVICE_UNAVAILABLE]) })]
pub async fn get_device_events(
    TokenSession(token): TokenSession<AuthorizedDeviceToken>,
    State(devices): State<Devices>,
    State(shutdown): State<CancellationToken>,
    State(revocations): State<Revocations>,
) -> ApiResult<NoApi<([(HeaderName, &'static str); 1], EventStream)>> {
    let revoked = access_revoked(revocations.subscribe(), token.authorized_device.id);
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

// Resolves once the authorized device `id` loses access. Missed
// announcements count as a loss: the client reconnects and is checked again.
async fn access_revoked(mut revocations: broadcast::Receiver<i32>, id: i32) {
    loop {
        match revocations.recv().await {
            Ok(revoked) if revoked != id => {}
            Ok(_) | Err(RecvError::Lagged(_)) => return,
            // `AppState` keeps the sender, so this doesn't happen.
            Err(RecvError::Closed) => std::future::pending().await,
        }
    }
}

// A client that falls behind gets a fresh snapshot instead of being
// disconnected; updates the snapshot already includes are skipped.
fn device_events(
    devices: Devices,
    first: (DeviceSnapshot, broadcast::Receiver<Arc<DeviceUpdate>>),
) -> impl futures::Stream<Item = DeviceEvent> {
    stream! {
        let mut next = Some(first);
        while let Some((snapshot, mut updates)) = next.take() {
            let mut seq = snapshot.seq;
            yield DeviceEvent::Snapshot(snapshot);
            loop {
                match updates.recv().await {
                    Ok(update) if update.seq <= seq => {}
                    Ok(update) => {
                        seq = update.seq;
                        yield DeviceEvent::Update(update);
                    }
                    // Start over from a fresh snapshot. If the hub has
                    // stopped, the stream ends; the client's reconnect then
                    // gets a 503.
                    Err(RecvError::Lagged(_)) => {
                        next = devices.watch().ok();
                        break;
                    }
                    // The hub stopped.
                    Err(RecvError::Closed) => break,
                }
            }
        }
    }
}

// aide can't describe `Sse`: document the 200 as a `text/event-stream` of
// `DeviceEvent`s, reusing the JSON schema aide generates for it.
fn document_event_stream(op: TransformOperation<'_>) -> TransformOperation<'_> {
    op.response_with::<200, Json<DeviceEvent>, _>(|mut response| {
        let content = &mut response.inner().content;
        if let Some(media) = content.shift_remove("application/json") {
            content.insert(String::from("text/event-stream"), media);
        }
        response.description(
            "Server-sent events: `snapshot`, then `device`, `removed`, `connection`, `preset` \
             and `preset_removed`. The event name says which `DeviceEvent` the data is; `id` \
             is its `seq`.",
        )
    })
}

pub fn router() -> ApiRouter<AppState> {
    ApiRouter::new()
        .typed_api_route(get_devices)
        .typed_api_route(get_device_events)
        .typed_api_route(get_device)
        .typed_api_route(perform_device_action)
        .typed_api_route(rename_device)
}
