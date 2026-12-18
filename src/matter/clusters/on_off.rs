use num_enum::{FromPrimitive, IntoPrimitive};
use serde::{Deserialize, Serialize};

use crate::matter::clusters::attribute;

pub const CLUSTER_ID: u32 = 0x0006;

#[derive(Clone, Copy, Debug, PartialEq, Eq, FromPrimitive, IntoPrimitive, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
#[repr(u8)]
pub enum StartUpOnOffEnum {
    Off = 0,
    On = 1,
    Toggle = 2,
    #[num_enum(catch_all)]
    Other(u8),
}

attribute!(OnOff, 0x0000, bool);
// `None` restores the state before the power loss.
attribute!(StartUpOnOff, 0x4003, Option<StartUpOnOffEnum>, writable);
