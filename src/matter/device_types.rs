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
    RootNode = 0x0016,
    OnOffLight = 0x0100,
    DimmableLight = 0x0101,
    OnOffPlugInUnit = 0x010A,
    DimmablePlugInUnit = 0x010B,
    ColorTemperatureLight = 0x010C,
    ExtendedColorLight = 0x010D,
    MountedOnOffControl = 0x010F,
    MountedDimmableLoadControl = 0x0110,
    #[num_enum(catch_all)]
    Other(u32),
}
