use schemars::JsonSchema;
use serde::Serialize;
use strum::IntoStaticStr;

use crate::models::device::{DeviceId, DeviceState};
use crate::models::preset::Preset;

// Every device up to `seq`; updates after it follow on the receiver.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct DeviceSnapshot {
    pub seq: u64,
    // matterjs-server is connected.
    pub connected: bool,
    pub devices: Vec<DeviceState>,
    pub presets: Vec<Preset>,
}

// Also the `data` of the SSE event named after its kind.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct DeviceUpdate {
    pub seq: u64,
    #[serde(flatten)]
    pub kind: DeviceUpdateKind,
}

// Full states, not deltas: a client replaces what it holds. The SSE event
// name is the variant's, in snake_case.
#[derive(Clone, Debug, Serialize, JsonSchema, IntoStaticStr)]
#[serde(untagged)]
#[strum(serialize_all = "snake_case")]
pub enum DeviceUpdateKind {
    Device { device: Box<DeviceState> },
    Removed { id: DeviceId },
    Connection { connected: bool },
    // A preset was created or changed.
    Preset { preset: Preset },
    PresetRemoved { id: i32 },
}
