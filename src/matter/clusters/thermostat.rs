use num_enum::{FromPrimitive, IntoPrimitive};
use serde::{Deserialize, Serialize};

use crate::matter::clusters::attribute;

pub const CLUSTER_ID: u32 = 0x0201;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromPrimitive, IntoPrimitive, Serialize, Deserialize,
)]
#[serde(from = "u8", into = "u8")]
#[repr(u8)]
pub enum SystemModeEnum {
    Off = 0,
    Auto = 1,
    Cool = 3,
    Heat = 4,
    EmergencyHeat = 5,
    Precooling = 6,
    FanOnly = 7,
    Dry = 8,
    Sleep = 9,
    #[num_enum(catch_all)]
    Other(u8),
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromPrimitive, IntoPrimitive, Serialize, Deserialize,
)]
#[serde(from = "u8", into = "u8")]
#[repr(u8)]
pub enum ControlSequenceOfOperationEnum {
    CoolingOnly = 0,
    CoolingWithReheat = 1,
    HeatingOnly = 2,
    HeatingWithReheat = 3,
    CoolingAndHeating = 4,
    CoolingAndHeatingWithReheat = 5,
    #[num_enum(catch_all)]
    Other(u8),
}

// Temperatures are in hundredths of a degree Celsius.
attribute!(LocalTemperature, 0x0000, Option<i16>);
attribute!(OccupiedCoolingSetpoint, 0x0011, i16, writable);
attribute!(OccupiedHeatingSetpoint, 0x0012, i16, writable);
attribute!(MinHeatSetpointLimit, 0x0015, i16);
attribute!(MaxHeatSetpointLimit, 0x0016, i16);
attribute!(MinCoolSetpointLimit, 0x0017, i16);
attribute!(MaxCoolSetpointLimit, 0x0018, i16);
// Present only with the AutoMode feature.
attribute!(MinSetpointDeadBand, 0x0019, i8);
attribute!(
    ControlSequenceOfOperation,
    0x001B,
    ControlSequenceOfOperationEnum
);
attribute!(SystemMode, 0x001C, SystemModeEnum, writable);
