use std::time::Duration;

use bitflags::bitflags;
use num_enum::{FromPrimitive, IntoPrimitive};
use serde::{Deserialize, Serialize};

use crate::matter::clusters::{attribute, command, numeric_bitmap, tenths};

pub const CLUSTER_ID: u32 = 0x0006;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, FromPrimitive, IntoPrimitive, Serialize, Deserialize,
)]
#[serde(from = "u8", into = "u8")]
#[repr(u8)]
pub enum StartUpOnOffEnum {
    Off = 0,
    On = 1,
    Toggle = 2,
    #[num_enum(catch_all)]
    Other(u8),
}

bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
    #[serde(into = "u8")]
    pub struct OnOffControlBitmap: u8 {
        const ACCEPT_ONLY_WHEN_ON = 1 << 0;
    }
}

numeric_bitmap!(OnOffControlBitmap);

attribute!(OnOff, 0x0000, bool);
// Tenths of a second left before an `OnWithTimedOff` switches off; comes with
// the Lighting feature.
attribute!(OnTime, 0x4001, u16);
// `None` restores the state before the power loss.
attribute!(StartUpOnOff, 0x4003, Option<StartUpOnOffEnum>, writable);

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Off {}

command!(Off, 0x00, "off");

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct On {}

command!(On, 0x01, "on");

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Toggle {}

command!(Toggle, 0x02, "toggle");

// Times are sent in tenths of a second, at most 6553.4 s.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnWithTimedOff {
    pub on_off_control: OnOffControlBitmap,
    #[serde(serialize_with = "tenths")]
    pub on_time: Duration,
    #[serde(serialize_with = "tenths")]
    pub off_wait_time: Duration,
}

command!(OnWithTimedOff, 0x42, "onWithTimedOff");
