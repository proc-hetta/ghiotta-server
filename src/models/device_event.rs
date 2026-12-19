use std::sync::Arc;

use axum::response::sse::Event;
use schemars::JsonSchema;
use serde::Serialize;
use strum::IntoStaticStr;
use tracing::error;

use crate::models::device::{DeviceId, DeviceState};
use crate::models::preset::Preset;

// Every device up to `seq`; updates after it follow on the receiver.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct DeviceSnapshot {
    pub seq: u64,
    /// matterjs-server is connected.
    pub connected: bool,
    pub devices: Vec<DeviceState>,
    pub presets: Vec<Preset>,
}

/// Also the `data` of the SSE event named after its kind.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct DeviceUpdate {
    pub seq: u64,
    #[serde(flatten)]
    pub kind: DeviceUpdateKind,
}

/// Full states, not deltas: a client replaces what it holds. The SSE event
/// name is the variant's, in `snake_case`.
#[derive(Clone, Debug, Serialize, JsonSchema, IntoStaticStr)]
#[serde(untagged)]
#[strum(serialize_all = "snake_case")]
pub enum DeviceUpdateKind {
    Device {
        device: Box<DeviceState>,
    },
    Removed {
        id: DeviceId,
    },
    Connection {
        connected: bool,
    },
    /// A preset was created or changed.
    Preset {
        preset: Preset,
    },
    PresetRemoved {
        id: i32,
    },
}

/// The `data` of each event; the SSE event name says which one it is.
#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
pub enum DeviceEvent {
    /// `event: snapshot`: every device and preset. The first event, and again
    /// after a client fell behind.
    Snapshot(DeviceSnapshot),
    /// `event: device`, `removed`, `connection`, `preset` or `preset_removed`.
    Update(Arc<DeviceUpdate>),
}

impl DeviceEvent {
    pub fn into_sse(self) -> Event {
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
