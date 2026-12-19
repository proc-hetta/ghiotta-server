use num_enum::{FromPrimitive, IntoPrimitive};
use serde::{Deserialize, Serialize};

// Matter device types (Descriptor `DeviceTypeList`), as far as we use them.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, FromPrimitive, IntoPrimitive, Serialize, Deserialize,
)]
#[serde(from = "u32", into = "u32")]
#[repr(u32)]
pub enum DeviceType {
    Aggregator = 0x000E,
    BridgedNode = 0x0013,
    ContactSensor = 0x0015,
    Fan = 0x002B,
    RootNode = 0x0016,
    WaterLeakDetector = 0x0043,
    RoomAirConditioner = 0x0072,
    OnOffLight = 0x0100,
    DimmableLight = 0x0101,
    OnOffPlugInUnit = 0x010A,
    DimmablePlugInUnit = 0x010B,
    ColorTemperatureLight = 0x010C,
    ExtendedColorLight = 0x010D,
    MountedOnOffControl = 0x010F,
    MountedDimmableLoadControl = 0x0110,
    LightSensor = 0x0106,
    OccupancySensor = 0x0107,
    WindowCovering = 0x0202,
    Thermostat = 0x0301,
    TemperatureSensor = 0x0302,
    PressureSensor = 0x0305,
    HumiditySensor = 0x0307,
    #[num_enum(catch_all)]
    Other(u32),
}
