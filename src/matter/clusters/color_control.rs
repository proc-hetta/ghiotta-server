use std::time::Duration;

use bitflags::bitflags;
use num_enum::{FromPrimitive, IntoPrimitive};
use serde::{Deserialize, Serialize};

use crate::matter::clusters::{ClusterCommand, attribute, tenths};

pub const CLUSTER_ID: u32 = 0x0300;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromPrimitive, IntoPrimitive, Serialize, Deserialize,
)]
#[serde(from = "u8", into = "u8")]
#[repr(u8)]
pub enum ColorModeEnum {
    CurrentHueAndCurrentSaturation = 0,
    CurrentXAndCurrentY = 1,
    ColorTemperatureMireds = 2,
    #[num_enum(catch_all)]
    Other(u8),
}

bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
    #[serde(into = "u8")]
    pub struct OptionsBitmap: u8 {
        const EXECUTE_IF_OFF = 1 << 0;
    }
}

impl From<OptionsBitmap> for u8 {
    fn from(bitmap: OptionsBitmap) -> Self {
        bitmap.bits()
    }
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

// In all commands, `options_mask` selects which bits of `options_override`
// apply, and `transition_time` is sent in tenths of a second.

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveToColorTemperature {
    pub color_temperature_mireds: u16,
    #[serde(serialize_with = "tenths")]
    pub transition_time: Duration,
    pub options_mask: OptionsBitmap,
    pub options_override: OptionsBitmap,
}

impl ClusterCommand for MoveToColorTemperature {
    const CLUSTER_ID: u32 = CLUSTER_ID;
    const COMMAND_ID: u32 = 0x0A;
    const NAME: &'static str = "moveToColorTemperature";
    type Response = ();
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveToColor {
    pub color_x: u16,
    pub color_y: u16,
    #[serde(serialize_with = "tenths")]
    pub transition_time: Duration,
    pub options_mask: OptionsBitmap,
    pub options_override: OptionsBitmap,
}

impl ClusterCommand for MoveToColor {
    const CLUSTER_ID: u32 = CLUSTER_ID;
    const COMMAND_ID: u32 = 0x07;
    const NAME: &'static str = "moveToColor";
    type Response = ();
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveToHueAndSaturation {
    pub hue: u8,
    pub saturation: u8,
    #[serde(serialize_with = "tenths")]
    pub transition_time: Duration,
    pub options_mask: OptionsBitmap,
    pub options_override: OptionsBitmap,
}

impl ClusterCommand for MoveToHueAndSaturation {
    const CLUSTER_ID: u32 = CLUSTER_ID;
    const COMMAND_ID: u32 = 0x06;
    const NAME: &'static str = "moveToHueAndSaturation";
    type Response = ();
}
