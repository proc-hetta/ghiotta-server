pub mod project;

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use axum::extract::FromRef;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::Serialize;
use serde_with::{DeserializeFromStr, SerializeDisplay};

use crate::AppState;
use crate::matter::MatterClient;
use crate::matter::protocol::{EndpointId, NodeId};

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

#[derive(Debug, thiserror::Error)]
pub enum DeviceError {
    #[error("device {0} not found")]
    NotFound(DeviceId),
}

// What routes use to reach devices. For now devices are projected on demand
// from the Matter node cache; a hub with its own change feed comes with SSE.
#[derive(Clone)]
pub struct Devices {
    matter: MatterClient,
}

impl FromRef<AppState> for Devices {
    fn from_ref(state: &AppState) -> Self {
        Self {
            matter: state.matter.clone(),
        }
    }
}

impl Devices {
    #[must_use]
    pub fn all(&self) -> Vec<DeviceState> {
        let connected = self.matter.is_connected();
        let mut devices: Vec<_> = self
            .matter
            .nodes()
            .values()
            .flat_map(|node| project::devices(node, connected))
            .collect();
        devices.sort_by_key(|device| device.id);
        devices
    }

    /// # Errors
    ///
    /// Returns [`DeviceError::NotFound`] if no supported device has this id.
    pub fn get(&self, id: DeviceId) -> Result<DeviceState, DeviceError> {
        self.matter
            .node(id.node_id)
            .and_then(|node| project::device(&node, id.endpoint_id, self.matter.is_connected()))
            .ok_or(DeviceError::NotFound(id))
    }
}
