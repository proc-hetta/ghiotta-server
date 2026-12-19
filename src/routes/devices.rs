use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use aide::NoApi;
use aide::axum::ApiRouter;
use aide::transform::TransformOperation;
use axum::Json;
use axum::extract::State;
use axum::response::sse::{Event, KeepAlive, KeepAliveStream, Sse};
use axum_typed_routing::{TypedApiRouter, api_route};
use axum_valid::Valid;
use futures::stream::BoxStream;
use futures::{StreamExt, stream};
use http::StatusCode;
use http::header::HeaderName;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;
use validator::Validate;

use crate::devices::preset::Preset;
use crate::devices::{
    Action, DeviceId, DeviceSnapshot, DeviceState, DeviceUpdate, DeviceUpdateKind, Devices,
};
use crate::extractors::{AdminToken, AuthorizedDeviceToken, PgConnection, TokenSession};
use crate::models::smart_device::{SmartDevice, save_names};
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

#[derive(Clone, Debug, Deserialize, Validate, JsonSchema)]
pub struct DeviceName {
    #[validate(length(min = 1, max = 64))]
    pub name: String,
}

#[api_route(PUT "/{id}/name" with AppState)]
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
    Device { seq: u64, device: DeviceState },
    Removed { seq: u64, id: DeviceId },
    Connection { seq: u64, connected: bool },
    // A preset was created or changed.
    Preset { seq: u64, preset: Preset },
    PresetRemoved { seq: u64, id: i32 },
}

impl DeviceEvent {
    fn into_sse(self) -> Event {
        let (name, seq) = match &self {
            Self::Snapshot(snapshot) => ("snapshot", snapshot.seq),
            Self::Device { seq, .. } => ("device", *seq),
            Self::Removed { seq, .. } => ("removed", *seq),
            Self::Connection { seq, .. } => ("connection", *seq),
            Self::Preset { seq, .. } => ("preset", *seq),
            Self::PresetRemoved { seq, .. } => ("preset_removed", *seq),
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

impl From<&DeviceUpdate> for DeviceEvent {
    fn from(update: &DeviceUpdate) -> Self {
        let seq = update.seq;
        match &update.kind {
            DeviceUpdateKind::Changed(device) => Self::Device {
                seq,
                device: device.clone(),
            },
            DeviceUpdateKind::Removed(id) => Self::Removed { seq, id: *id },
            DeviceUpdateKind::Connection { connected } => Self::Connection {
                seq,
                connected: *connected,
            },
            DeviceUpdateKind::PresetChanged(preset) => Self::Preset {
                seq,
                preset: preset.clone(),
            },
            DeviceUpdateKind::PresetRemoved(id) => Self::PresetRemoved { seq, id: *id },
        }
    }
}

const KEEP_ALIVE: Duration = Duration::from_secs(15);

type EventStream = Sse<KeepAliveStream<BoxStream<'static, Result<Event, Infallible>>>>;

// A snapshot, then every change, as server-sent events. Ends on shutdown, or
// if the device hub stops.
#[api_route(GET "/events" with AppState { transform: |op| document_event_stream(op) })]
#[expect(
    clippy::unused_async,
    reason = "#[api_route] requires an async handler"
)]
pub async fn get_device_events(
    _: TokenSession<AuthorizedDeviceToken>,
    State(devices): State<Devices>,
    State(shutdown): State<CancellationToken>,
) -> ApiResult<NoApi<([(HeaderName, &'static str); 1], EventStream)>> {
    let first = devices.watch()?;
    let events = device_events(devices, first)
        .map(|event| Ok(event.into_sse()))
        .take_until(shutdown.cancelled_owned())
        .boxed();
    // Proxies like nginx would otherwise buffer the stream.
    let no_buffering = [(HeaderName::from_static("x-accel-buffering"), "no")];
    Ok(NoApi((
        no_buffering,
        Sse::new(events).keep_alive(KeepAlive::new().interval(KEEP_ALIVE)),
    )))
}

struct StreamState {
    devices: Devices,
    // `None` when the next event must be a fresh snapshot.
    updates: Option<broadcast::Receiver<Arc<DeviceUpdate>>>,
    pending: Option<DeviceSnapshot>,
    seq: u64,
}

// A client that falls behind gets a fresh snapshot instead of being
// disconnected; updates the snapshot already includes are skipped.
fn device_events(
    devices: Devices,
    (snapshot, updates): (DeviceSnapshot, broadcast::Receiver<Arc<DeviceUpdate>>),
) -> impl futures::Stream<Item = DeviceEvent> {
    let state = StreamState {
        devices,
        updates: Some(updates),
        pending: Some(snapshot),
        seq: 0,
    };
    stream::unfold(state, |mut state| async move {
        loop {
            if let Some(snapshot) = state.pending.take() {
                state.seq = snapshot.seq;
                return Some((DeviceEvent::Snapshot(snapshot), state));
            }
            let Some(updates) = &mut state.updates else {
                // Fell behind: start over from a fresh snapshot. If the hub
                // has stopped, end the stream; the client's reconnect then
                // gets a 503.
                let (snapshot, updates) = state.devices.watch().ok()?;
                state.updates = Some(updates);
                state.pending = Some(snapshot);
                continue;
            };
            match updates.recv().await {
                Ok(update) if update.seq <= state.seq => {}
                Ok(update) => {
                    state.seq = update.seq;
                    return Some((DeviceEvent::from(&*update), state));
                }
                Err(RecvError::Lagged(_)) => state.updates = None,
                // The hub stopped.
                Err(RecvError::Closed) => return None,
            }
        }
    })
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
            "Server-sent events: `snapshot`, then `device`, `removed` and `connection`. \
             The event name says which `DeviceEvent` the data is; `id` is its `seq`.",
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
