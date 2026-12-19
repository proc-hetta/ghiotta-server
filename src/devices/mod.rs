mod actions;
mod hub;
pub mod preset;
pub mod project;
mod units;

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use futures::future::join_all;
use num_enum::{IntoPrimitive, TryFromPrimitive};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use serde_with::{DeserializeFromStr, SerializeDisplay, skip_serializing_none};
use strum::{EnumDiscriminants, EnumIter, IntoStaticStr};
use tokio::sync::{MutexGuard, broadcast};
use tokio_util::sync::CancellationToken;

use crate::devices::preset::{Preset, PresetEntry, PresetState};
use crate::matter::MatterClient;
use crate::matter::error::MatterError;
use crate::matter::protocol::{
    CommissionFailureReason, EndpointId, ErrorCode, MatterNode, NodeId, Status,
};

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

// In order of precedence, for an endpoint with several device types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Light,
    Relay,
    Cover,
    Thermostat,
    Fan,
    Sensor,
}

// The complete state of one device. Optional fields are present only when the
// device supports them; `Option<Option<_>>` fields are `null` while the device
// reports no value.
#[skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct DeviceState {
    pub id: DeviceId,
    // Given by the user; `null` until named.
    #[serialize_always]
    pub name: Option<String>,
    pub kind: DeviceKind,
    // The node is reachable and matterjs-server is connected.
    pub online: bool,
    // Lights and relays.
    pub on: Option<bool>,
    // What the device does when power comes back; `null` for a value we
    // don't know.
    pub power_on_behavior: Option<Option<PowerOnBehavior>>,
    // 1–100 %.
    pub brightness: Option<Option<u8>>,
    pub color_temperature: Option<ColorTemperature>,
    pub color: Option<Color>,
    // Sensors. `temperature` is also a thermostat's room temperature.
    // °C.
    pub temperature: Option<Option<f64>>,
    // Relative humidity, %.
    pub humidity: Option<Option<f64>>,
    // hPa.
    pub pressure: Option<Option<i16>>,
    // lux.
    pub illuminance: Option<Option<f64>>,
    pub occupied: Option<bool>,
    // A contact sensor: `true` when closed.
    pub contact: Option<bool>,
    // A leak detector: `true` when it detects water.
    pub leak: Option<bool>,
    // %, for battery-powered devices.
    pub battery: Option<Option<u8>>,
    // Covers, in % open: 100 is fully open.
    pub position: Option<Option<u8>>,
    pub target_position: Option<Option<u8>>,
    pub tilt: Option<Option<u8>>,
    pub moving: Option<bool>,
    // Thermostats. `modes` are the ones `set_mode` accepts.
    pub mode: Option<ThermostatMode>,
    pub modes: Option<Vec<ThermostatMode>>,
    pub heating_setpoint: Option<Setpoint>,
    pub cooling_setpoint: Option<Setpoint>,
    // What the equipment is doing right now.
    pub running: Option<ThermostatRunning>,
    // Fans, and devices with one (e.g. air conditioners). `fan_modes` are the
    // ones `set_fan_mode` accepts.
    pub fan_mode: Option<FanMode>,
    pub fan_modes: Option<Vec<FanMode>>,
    // What `POST /devices/{id}/actions` accepts for this device.
    pub actions: Vec<ActionKind>,
}

// The same values as Matter's `SystemMode`, which they convert to and from.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    JsonSchema,
    TryFromPrimitive,
    IntoPrimitive,
)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum ThermostatMode {
    Off = 0,
    Auto = 1,
    Cool = 3,
    Heat = 4,
    EmergencyHeat = 5,
    Precooling = 6,
    FanOnly = 7,
    Dry = 8,
    Sleep = 9,
}

// Matter's `StartUpOnOff`; `previous` is its `null`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PowerOnBehavior {
    Off,
    On,
    Toggle,
    // The state before the power went off.
    Previous,
}

// Matter's Identify effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IdentifyEffect {
    Blink,
    Breathe,
    // Confirms an action, e.g. a green flash.
    Okay,
    ChannelChange,
    // Ends the current effect after its current cycle.
    Finish,
    // Ends the current effect at once.
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ThermostatRunning {
    Idle,
    Heating,
    Cooling,
    // Only the fan.
    Fan,
}

// The same values as Matter's `FanMode`, which they convert to and from.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    JsonSchema,
    TryFromPrimitive,
    IntoPrimitive,
)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum FanMode {
    Off = 0,
    Low = 1,
    Medium = 2,
    High = 3,
    On = 4,
    Auto = 5,
    Smart = 6,
}

// °C, with the range the thermostat accepts.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, JsonSchema)]
pub struct Setpoint {
    pub celsius: f64,
    pub min: f64,
    pub max: f64,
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
    // Switches the device on, and off again after at least `seconds`.
    OnFor {
        #[schemars(range(min = 1, max = 6553))]
        seconds: u16,
    },
    // One of `off`, `on`, `toggle`, `previous`.
    SetPowerOnBehavior {
        power_on_behavior: PowerOnBehavior,
    },
    // Also switches the device on.
    SetBrightness {
        #[schemars(range(min = 1, max = 100))]
        brightness: u8,
    },
    // Doesn't switch the device on or off: a light that is off shows it when
    // it next turns on.
    SetBrightnessOnly {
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
    // A visual effect, e.g. to find a light.
    TriggerEffect {
        effect: IdentifyEffect,
    },
    Open,
    Close,
    Stop,
    // % open.
    SetPosition {
        #[schemars(range(max = 100))]
        position: u8,
    },
    // % open.
    SetTilt {
        #[schemars(range(max = 100))]
        tilt: u8,
    },
    // One of the thermostat's `modes`.
    SetMode {
        mode: ThermostatMode,
    },
    // °C, clamped to the thermostat's range.
    SetHeatingSetpoint {
        celsius: f64,
    },
    SetCoolingSetpoint {
        celsius: f64,
    },
    // One of the device's `fan_modes`.
    SetFanMode {
        fan_mode: FanMode,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum DeviceError {
    #[error("device {0} not found")]
    NotFound(DeviceId),
    #[error("preset {0} not found")]
    PresetNotFound(i32),
    #[error("device {0} is offline")]
    Offline(DeviceId),
    // Its bridge reports it unreachable.
    #[error("device {0} can't be reached through its bridge")]
    Unreachable(DeviceId),
    #[error("the device doesn't support {0:?}")]
    Unsupported(ActionKind),
    #[error("invalid value: {0}")]
    InvalidValue(String),
    #[error("device {0} has no state a preset can restore")]
    NotRestorable(DeviceId),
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

// What went wrong with a device, for responses that report several devices'
// outcomes at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceErrorKind {
    NotFound,
    // Unreachable, not ready, or matterjs-server is disconnected.
    Offline,
    Unsupported,
    InvalidValue,
    Busy,
    // No answer in time.
    Timeout,
    Failed,
}

impl DeviceError {
    #[must_use]
    pub fn kind(&self) -> DeviceErrorKind {
        match self {
            Self::NotFound(_) | Self::PresetNotFound(_) => DeviceErrorKind::NotFound,
            Self::Offline(_) | Self::Unreachable(_) => DeviceErrorKind::Offline,
            Self::Unsupported(_) | Self::NotRestorable(_) => DeviceErrorKind::Unsupported,
            Self::InvalidValue(_) => DeviceErrorKind::InvalidValue,
            Self::Unavailable => DeviceErrorKind::Failed,
            Self::Matter(e) => DeviceErrorKind::from(e),
        }
    }
}

// The one classification of Matter failures; HTTP statuses derive from it.
// A status the device sent comes first, then the commissioning failure
// reason, then the server's error code.
impl From<&MatterError> for DeviceErrorKind {
    fn from(e: &MatterError) -> Self {
        match e {
            MatterError::Disconnected => Self::Offline,
            MatterError::Timeout => Self::Timeout,
            MatterError::Status { status, .. } => Self::by_status(*status).unwrap_or(Self::Failed),
            MatterError::Server {
                code,
                status,
                reason,
                ..
            } => status
                .and_then(Self::by_status)
                .unwrap_or_else(|| reason.map_or_else(|| Self::by_code(*code), Self::by_reason)),
            MatterError::Protocol(_) => Self::Failed,
        }
    }
}

impl DeviceErrorKind {
    fn by_status(status: Status) -> Option<Self> {
        match status {
            Status::UnsupportedCommand
            | Status::UnsupportedCluster
            | Status::UnsupportedEndpoint => Some(Self::Unsupported),
            Status::ConstraintError => Some(Self::InvalidValue),
            Status::Busy => Some(Self::Busy),
            Status::Timeout => Some(Self::Timeout),
            _ => None,
        }
    }

    fn by_reason(reason: CommissionFailureReason) -> Self {
        match reason {
            // No device answered with this code.
            CommissionFailureReason::NotDiscovered => Self::NotFound,
            // A wrong or malformed code, or a device that isn't certified.
            CommissionFailureReason::PasscodeMismatch
            | CommissionFailureReason::InvalidPayload
            | CommissionFailureReason::AttestationRejected => Self::InvalidValue,
            CommissionFailureReason::Timeout => Self::Timeout,
            CommissionFailureReason::Other => Self::Failed,
        }
    }

    fn by_code(code: ErrorCode) -> Self {
        match code {
            ErrorCode::NodeNotReady | ErrorCode::NodeNotResolving => Self::Offline,
            ErrorCode::NodeNotExists => Self::NotFound,
            _ => Self::Failed,
        }
    }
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
    // just commissioned, with their names; in endpoint order.
    #[must_use]
    pub fn devices_of(&self, node: &MatterNode) -> Vec<DeviceState> {
        let mut devices = project::devices(node, self.matter.is_connected());
        self.hub.name(&mut devices);
        devices
    }

    // Records changed names; devices that exist are published again with
    // their new name.
    pub fn set_names(&self, names: impl IntoIterator<Item = (DeviceId, String)>) {
        self.hub.set_names(names);
    }

    // Forgets the names of a removed node, and takes its devices out of the
    // presets.
    pub fn forget_node(&self, node_id: NodeId) {
        self.hub.forget_node(node_id);
    }

    // The nodes that have names or devices in presets.
    #[must_use]
    pub fn remembered_nodes(&self) -> BTreeSet<NodeId> {
        self.hub.remembered_nodes()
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

    // Held while a preset change is saved and then recorded here, so
    // concurrent changes reach the hub in the order they were saved. Removing
    // a node holds it too, as it changes presets.
    pub async fn lock_presets(&self) -> MutexGuard<'_, ()> {
        self.hub.lock_presets().await
    }

    // The current state of the devices, to save in a preset; each device
    // once, sorted.
    /// # Errors
    ///
    /// [`DeviceError::NotFound`] for an unknown device,
    /// [`DeviceError::Offline`] for one whose state may be stale,
    /// [`DeviceError::NotRestorable`] for a sensor.
    pub fn freeze(&self, ids: &[DeviceId]) -> Result<Vec<PresetEntry>, DeviceError> {
        let ids: BTreeSet<DeviceId> = ids.iter().copied().collect();
        ids.into_iter()
            .map(|id| {
                let device = self.get(id)?;
                if !device.online {
                    return Err(DeviceError::Offline(id));
                }
                let state = PresetState::freeze(&device).ok_or(DeviceError::NotRestorable(id))?;
                Ok(PresetEntry { id, state })
            })
            .collect()
    }

    // Restores every device of the preset at once; each device's actions go
    // in order and stop at the first failure.
    pub async fn apply(&self, preset: &Preset) -> Vec<(DeviceId, Result<(), DeviceError>)> {
        join_all(preset.devices.iter().map(|entry| async move {
            for action in entry.state.actions() {
                if let Err(e) = self.perform(entry.id, action).await {
                    return (entry.id, Err(e));
                }
            }
            (entry.id, Ok(()))
        }))
        .await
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
        // Refused at once: the bridge already says it can't reach the device.
        if !project::reachable(&node, id.endpoint_id) {
            return Err(DeviceError::Unreachable(id));
        }
        actions::perform(&self.matter, &node, id.endpoint_id, action).await
    }
}
