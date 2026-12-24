use std::time::Duration;

use bitflags::bitflags;
use num_enum::{FromPrimitive, IntoPrimitive};
use serde::{Deserialize, Serialize};

use crate::matter::clusters::{attribute, command, numeric_bitmap, tenths};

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

numeric_bitmap!(OptionsBitmap);

#[derive(Clone, Copy, Debug, PartialEq, Eq, IntoPrimitive, Serialize)]
#[serde(into = "u8")]
#[repr(u8)]
pub enum ColorLoopActionEnum {
    Deactivate = 0,
    ActivateFromColorLoopStartEnhancedHue = 1,
    ActivateFromEnhancedCurrentHue = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, IntoPrimitive, Serialize)]
#[serde(into = "u8")]
#[repr(u8)]
pub enum ColorLoopDirectionEnum {
    Decrement = 0,
    Increment = 1,
}

bitflags! {
    // Which fields of `ColorLoopSet` apply.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
    #[serde(into = "u8")]
    pub struct UpdateFlagsBitmap: u8 {
        const UPDATE_ACTION = 1 << 0;
        const UPDATE_DIRECTION = 1 << 1;
        const UPDATE_TIME = 1 << 2;
        const UPDATE_START_HUE = 1 << 3;
    }
}

numeric_bitmap!(UpdateFlagsBitmap);

// Hue and saturation 0–254; x and y are CIE 1931 values × 65536.
attribute!(CurrentHue, 0x0000, u8);
attribute!(CurrentSaturation, 0x0001, u8);
attribute!(CurrentX, 0x0003, u16);
attribute!(CurrentY, 0x0004, u16);
attribute!(ColorTemperatureMireds, 0x0007, u16);
attribute!(ColorMode, 0x0008, ColorModeEnum);
// 0–65535 is a full turn.
attribute!(EnhancedCurrentHue, 0x4000, u16);
// 0 or 1.
attribute!(ColorLoopActive, 0x4002, u8);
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

command!(MoveToColorTemperature, 0x0A, "moveToColorTemperature");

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

command!(MoveToColor, 0x07, "moveToColor");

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

command!(MoveToHueAndSaturation, 0x06, "moveToHueAndSaturation");

// `time` is in seconds per full turn, `start_hue` an enhanced hue.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorLoopSet {
    pub update_flags: UpdateFlagsBitmap,
    pub action: ColorLoopActionEnum,
    pub direction: ColorLoopDirectionEnum,
    pub time: u16,
    pub start_hue: u16,
    pub options_mask: OptionsBitmap,
    pub options_override: OptionsBitmap,
}

command!(ColorLoopSet, 0x44, "colorLoopSet");
