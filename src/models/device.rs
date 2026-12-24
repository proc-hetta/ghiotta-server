use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use num_enum::{IntoPrimitive, TryFromPrimitive};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use serde_with::{DeserializeFromStr, SerializeDisplay, skip_serializing_none};

use crate::matter::protocol::{EndpointId, NodeId};
use crate::models::action::ActionKind;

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

// What a device is within its kind, for the kinds that cover several things.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceSubtype {
    // A relay that is plugged into a socket.
    Plug,
    // A relay that is wired in: in a wall box, a ceiling, an appliance.
    Mounted,
    // A thermostat that is an air conditioner.
    AirConditioner,
}

/// The complete state of one device. Optional fields are present only when the
/// device supports them; some of them are `null` while the device reports no
/// value.
#[skip_serializing_none]
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct DeviceState {
    pub id: DeviceId,
    /// Given by the user; `null` until named.
    #[serialize_always]
    pub name: Option<String>,
    pub kind: DeviceKind,
    /// Absent when there is nothing to add to `kind`, or it can't be told: a
    /// plug and a mounted relay made before Matter 1.4.2 may look the same.
    pub subtype: Option<DeviceSubtype>,
    /// The node is reachable and matterjs-server is connected.
    pub online: bool,
    /// Lights and relays.
    pub on: Option<bool>,
    /// What the device does when power comes back; `null` for a value we
    /// don't know.
    pub power_on_behavior: Option<Option<PowerOnBehavior>>,
    /// How long switching on and off and changing the brightness take to fade,
    /// in seconds. Only for devices that let it be set; others may still fade
    /// in their own time. A device may have times of its own for switching on
    /// or off, not shown here, until `set_fade` clears them.
    pub fade_seconds: Option<f64>,
    /// 1–100 %.
    pub brightness: Option<Option<u8>>,
    pub color_temperature: Option<ColorTemperature>,
    pub color: Option<Color>,
    /// The light is cycling through the hues; `color` follows it, about once a
    /// second.
    pub color_loop: Option<bool>,
    /// Sensors. `temperature` is also a thermostat's room temperature.
    /// °C.
    pub temperature: Option<Option<f64>>,
    /// Relative humidity, %.
    pub humidity: Option<Option<f64>>,
    /// hPa.
    pub pressure: Option<Option<i16>>,
    /// lux.
    pub illuminance: Option<Option<f64>>,
    pub occupied: Option<bool>,
    /// A contact sensor: `true` when closed.
    pub contact: Option<bool>,
    /// A leak detector: `true` when it detects water.
    pub leak: Option<bool>,
    /// %, for battery-powered devices.
    pub battery: Option<Option<u8>>,
    /// Covers, in % open: 100 is fully open.
    pub position: Option<Option<u8>>,
    pub target_position: Option<Option<u8>>,
    pub tilt: Option<Option<u8>>,
    pub moving: Option<bool>,
    /// Thermostats. `modes` are the ones `set_mode` accepts.
    pub mode: Option<ThermostatMode>,
    pub modes: Option<Vec<ThermostatMode>>,
    pub heating_setpoint: Option<Setpoint>,
    pub cooling_setpoint: Option<Setpoint>,
    /// What the equipment is doing right now.
    pub running: Option<ThermostatRunning>,
    /// Fans, and devices with one (e.g. air conditioners). `fan_modes` are the
    /// ones `set_fan_mode` accepts.
    pub fan_mode: Option<FanMode>,
    pub fan_modes: Option<Vec<FanMode>>,
    /// What `POST /devices/{id}/actions` accepts for this device.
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

/// °C, with the range the thermostat accepts.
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

/// The light's current colour, by the mode it is in.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Color {
    /// Hue in degrees (0–360), saturation in % (0–100).
    Hs { hue: u16, saturation: u8 },
    /// CIE 1931 coordinates (0–1).
    Xy { x: f64, y: f64 },
    /// The light shows `color_temperature`.
    Temperature,
}
