use std::time::Duration;

use bitflags::bitflags;
use serde::Serialize;

use crate::matter::clusters::{attribute, command, numeric_bitmap, optional_tenths};

pub const CLUSTER_ID: u32 = 0x0008;

bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
    #[serde(into = "u8")]
    pub struct OptionsBitmap: u8 {
        const EXECUTE_IF_OFF = 1 << 0;
        const COUPLE_COLOR_TEMP_TO_LEVEL = 1 << 1;
    }
}

numeric_bitmap!(OptionsBitmap);

// Levels are 0–254, between `MinLevel` and `MaxLevel`.
attribute!(CurrentLevel, 0x0000, Option<u8>);
attribute!(MinLevel, 0x0002, u8);
attribute!(MaxLevel, 0x0003, u8);

// `options_mask` selects which bits of `options_override` apply to this
// command. `transition_time` is sent in tenths of a second; `None` uses the
// device's default.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveToLevel {
    pub level: u8,
    #[serde(serialize_with = "optional_tenths")]
    pub transition_time: Option<Duration>,
    pub options_mask: OptionsBitmap,
    pub options_override: OptionsBitmap,
}

command!(MoveToLevel, 0x00, "moveToLevel");

// Same as `MoveToLevel`, and also switches the device on (level > min) or
// off (level = min).
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveToLevelWithOnOff {
    pub level: u8,
    #[serde(serialize_with = "optional_tenths")]
    pub transition_time: Option<Duration>,
    pub options_mask: OptionsBitmap,
    pub options_override: OptionsBitmap,
}

command!(MoveToLevelWithOnOff, 0x04, "moveToLevelWithOnOff");
