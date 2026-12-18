use num_enum::{FromPrimitive, IntoPrimitive};
use serde::{Deserialize, Serialize};

use crate::matter::clusters::attribute;

pub const CLUSTER_ID: u32 = 0x0300;

#[derive(Clone, Copy, Debug, PartialEq, Eq, FromPrimitive, IntoPrimitive, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
#[repr(u8)]
pub enum ColorModeEnum {
    CurrentHueAndCurrentSaturation = 0,
    CurrentXAndCurrentY = 1,
    ColorTemperatureMireds = 2,
    #[num_enum(catch_all)]
    Other(u8),
}

// Hue and saturation 0–254; x and y are CIE 1931 values × 65536.
attribute!(CurrentHue, 0x0000, u8);
attribute!(CurrentSaturation, 0x0001, u8);
attribute!(CurrentX, 0x0003, u16);
attribute!(CurrentY, 0x0004, u16);
attribute!(ColorTemperatureMireds, 0x0007, u16);
attribute!(ColorMode, 0x0008, ColorModeEnum);
attribute!(ColorTempPhysicalMinMireds, 0x400B, u16);
attribute!(ColorTempPhysicalMaxMireds, 0x400C, u16);
