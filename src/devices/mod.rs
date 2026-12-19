mod actions;
mod hub;
pub mod preset;
pub mod project;
mod units;

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use serde_with::{DeserializeFromStr, SerializeDisplay};
use strum::{EnumDiscriminants, EnumIter};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use crate::devices::preset::Preset;
use crate::matter::MatterClient;
use crate::matter::error::MatterError;
use crate::matter::protocol::{EndpointId, MatterNode, NodeId};

// One controllable thing: a Matter endpoint. Written "node:endpoint", e.g. "5:1".
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, SerializeDisplay, DeserializeFromStr,
)]
pub struct DeviceId {
    pub node_id: NodeId,
    pub endpoint_id: EndpointId,
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.node_id, self.endpoint_id)
    }
}

#[derive(Debug, thiserror::Error)]
#[error("invalid device id {0:?}, expected \"node:endpoint\"")]
pub struct ParseDeviceIdError(String);

impl FromStr for DeviceId {
    type Err = ParseDeviceIdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let error = || ParseDeviceIdError(s.to_owned());
        let (node_id, endpoint_id) = s.split_once(':').ok_or_else(error)?;
        Ok(Self {
            node_id: NodeId(node_id.parse().map_err(|_| error())?),
            endpoint_id: EndpointId(endpoint_id.parse().map_err(|_| error())?),
        })
    }
}

impl JsonSchema for DeviceId {
    fn schema_name() -> Cow<'static, str> {
        "DeviceId".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "pattern": "^[0-9]+:[0-9]+$",
            "examples": ["5:1"],
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Light,
    Relay,
}

// The complete state of one device. Optional fields are present only when the
// device supports them.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct DeviceState {
    pub id: DeviceId,
    // Given by the user; `null` until named.
    pub name: Option<String>,
    pub kind: DeviceKind,
    // The node is reachable and matterjs-server is connected.
    pub online: bool,
    pub on: bool,
    // 1–100 %, `null` if the device doesn't report its level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brightness: Option<Option<u8>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_temperature: Option<ColorTemperature>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    // What `POST /devices/{id}/actions` accepts for this device.
    pub actions: Vec<ActionKind>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ColorTemperature {
    pub kelvin: u16,
    pub min_kelvin: u16,
    pub max_kelvin: u16,
}

// The light's current colour, by the mode it is in.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Color {
    // Hue in degrees (0–360), saturation in % (0–100).
    Hs { hue: u16, saturation: u8 },
    // CIE 1931 coordinates (0–1).
    Xy { x: f64, y: f64 },
    // The light shows `color_temperature`.
    Temperature,
}

// What a client asks a device to do, in the API's units. `ActionKind` is
// the same list without the values, named like the `action` tag.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, EnumDiscriminants)]
#[serde(tag = "action", rename_all = "snake_case")]
#[strum_discriminants(name(ActionKind), derive(Serialize, JsonSchema, EnumIter))]
#[strum_discriminants(serde(rename_all = "snake_case"))]
pub enum Action {
    On,
    Off,
    Toggle,
    // Also switches the device on.
    SetBrightness {
        #[schemars(range(min = 1, max = 100))]
        brightness: u8,
    },
    // Clamped to the light's range.
    SetColorTemperature {
        kelvin: u16,
    },
    SetColorHs {
        #[schemars(range(max = 360))]
        hue: u16,
        #[schemars(range(max = 100))]
        saturation: u8,
    },
    SetColorXy {
        #[schemars(range(min = 0.0, max = 1.0))]
        x: f64,
        #[schemars(range(min = 0.0, max = 1.0))]
        y: f64,
    },
    // Zero stops identifying.
    Identify {
        seconds: u16,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum DeviceError {
    #[error("device {0} not found")]
    NotFound(DeviceId),
    #[error("preset {0} not found")]
    PresetNotFound(i32),
    #[error("the device doesn't support {0:?}")]
    Unsupported(ActionKind),
    #[error("invalid value: {0}")]
    InvalidValue(String),
    #[error("the device hub has stopped")]
    Unavailable,
    #[error(transparent)]
    Matter(#[from] MatterError),
}

// Every device up to `seq`; updates after it follow on the receiver.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct DeviceSnapshot {
    pub seq: u64,
    // matterjs-server is connected.
    pub connected: bool,
    pub devices: Vec<DeviceState>,
    pub presets: Vec<Preset>,
}

#[derive(Clone, Debug)]
pub struct DeviceUpdate {
    pub seq: u64,
    pub kind: DeviceUpdateKind,
}

// Full states, not deltas: a client replaces what it holds.
#[derive(Clone, Debug)]
pub enum DeviceUpdateKind {
    Changed(DeviceState),
    Removed(DeviceId),
    Connection { connected: bool },
    PresetChanged(Preset),
    PresetRemoved(i32),
}

// What routes use to reach devices: a cheap `Clone` handle to the device hub,
// whose task keeps every device current from the Matter node cache.
#[derive(Clone)]
pub struct Devices {
    matter: MatterClient,
    hub: Arc<hub::Hub>,
}

impl Devices {
    // `names` and `presets` are the stored ones.
    #[must_use]
    pub fn spawn(
        matter: MatterClient,
        names: HashMap<DeviceId, String>,
        presets: Vec<Preset>,
        shutdown: CancellationToken,
    ) -> Self {
        let hub = hub::Hub::spawn(matter.clone(), names, presets, shutdown);
        Self { matter, hub }
    }

    // The devices of a node that may not have reached the hub yet, e.g. one
    // just commissioned, with their names.
    #[must_use]
    pub fn devices_of(&self, node: &MatterNode) -> Vec<DeviceState> {
        let mut devices = project::devices(node, self.matter.is_connected());
        self.hub.name(&mut devices);
        devices
    }

    // Records changed names (`None` removes one); devices that exist are
    // published again with their new name.
    pub fn set_names(&self, names: impl IntoIterator<Item = (DeviceId, Option<String>)>) {
        self.hub.set_names(names);
    }

    // Forgets the names of a removed node, and takes its devices out of the
    // presets.
    pub fn forget_node(&self, node_id: NodeId) {
        self.hub.forget_node(node_id);
    }

    #[must_use]
    pub fn presets(&self) -> Vec<Preset> {
        self.hub.presets()
    }

    /// # Errors
    ///
    /// Returns [`DeviceError::PresetNotFound`] if no preset has this id.
    pub fn preset(&self, id: i32) -> Result<Preset, DeviceError> {
        self.hub.preset(id).ok_or(DeviceError::PresetNotFound(id))
    }

    // Records a created or changed preset, after it is saved.
    pub fn set_preset(&self, preset: Preset) {
        self.hub.set_preset(preset);
    }

    pub fn remove_preset(&self, id: i32) {
        self.hub.remove_preset(id);
    }

    #[must_use]
    pub fn all(&self) -> Vec<DeviceState> {
        self.hub.all()
    }

    /// # Errors
    ///
    /// Returns [`DeviceError::NotFound`] if no supported device has this id.
    pub fn get(&self, id: DeviceId) -> Result<DeviceState, DeviceError> {
        self.hub.get(id).ok_or(DeviceError::NotFound(id))
    }

    // The snapshot holds everything up to its `seq`; the receiver gets every
    // update after it.
    /// # Errors
    ///
    /// Returns [`DeviceError::Unavailable`] if the hub has stopped.
    pub fn watch(
        &self,
    ) -> Result<(DeviceSnapshot, broadcast::Receiver<Arc<DeviceUpdate>>), DeviceError> {
        self.hub.watch().ok_or(DeviceError::Unavailable)
    }

    // Returns once the device has accepted the command; the new state follows
    // through the attribute reports.
    /// # Errors
    ///
    /// [`DeviceError::NotFound`] for an unknown device,
    /// [`DeviceError::Unsupported`] or [`DeviceError::InvalidValue`] for an
    /// action it can't perform, [`DeviceError::Matter`] if sending fails.
    pub async fn perform(&self, id: DeviceId, action: Action) -> Result<(), DeviceError> {
        let node = self
            .matter
            .node(id.node_id)
            .filter(|node| project::device(node, id.endpoint_id, false).is_some())
            .ok_or(DeviceError::NotFound(id))?;
        actions::perform(&self.matter, &node, id.endpoint_id, action).await
    }
}
