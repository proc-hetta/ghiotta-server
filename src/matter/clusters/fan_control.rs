use num_enum::{FromPrimitive, IntoPrimitive};
use serde::{Deserialize, Serialize};

use crate::matter::clusters::attribute;

pub const CLUSTER_ID: u32 = 0x0202;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromPrimitive, IntoPrimitive, Serialize, Deserialize,
)]
#[serde(from = "u8", into = "u8")]
#[repr(u8)]
pub enum FanModeEnum {
    Off = 0,
    Low = 1,
    Medium = 2,
    High = 3,
    On = 4,
    Auto = 5,
    Smart = 6,
    #[num_enum(catch_all)]
    Other(u8),
}

// The modes a fan offers.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromPrimitive, IntoPrimitive, Serialize, Deserialize,
)]
#[serde(from = "u8", into = "u8")]
#[repr(u8)]
pub enum FanModeSequenceEnum {
    OffLowMedHigh = 0,
    OffLowHigh = 1,
    OffLowMedHighAuto = 2,
    OffLowHighAuto = 3,
    OffHighAuto = 4,
    OffHigh = 5,
    #[num_enum(catch_all)]
    Other(u8),
}

attribute!(FanMode, 0x0000, FanModeEnum, writable);
attribute!(FanModeSequence, 0x0001, FanModeSequenceEnum);
