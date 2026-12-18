use std::time::Duration;

use bitflags::bitflags;
use num_enum::{FromPrimitive, IntoPrimitive};
use serde::{Deserialize, Serialize};

use crate::matter::clusters::{ClusterCommand, attribute, tenths};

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

impl From<OnOffControlBitmap> for u8 {
    fn from(bitmap: OnOffControlBitmap) -> Self {
        bitmap.bits()
    }
}

attribute!(OnOff, 0x0000, bool);
// `None` restores the state before the power loss.
attribute!(StartUpOnOff, 0x4003, Option<StartUpOnOffEnum>, writable);

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Off {}

impl ClusterCommand for Off {
    const CLUSTER_ID: u32 = CLUSTER_ID;
    const COMMAND_ID: u32 = 0x00;
    const NAME: &'static str = "off";
    type Response = ();
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct On {}

impl ClusterCommand for On {
    const CLUSTER_ID: u32 = CLUSTER_ID;
    const COMMAND_ID: u32 = 0x01;
    const NAME: &'static str = "on";
    type Response = ();
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Toggle {}

impl ClusterCommand for Toggle {
    const CLUSTER_ID: u32 = CLUSTER_ID;
    const COMMAND_ID: u32 = 0x02;
    const NAME: &'static str = "toggle";
    type Response = ();
}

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

impl ClusterCommand for OnWithTimedOff {
    const CLUSTER_ID: u32 = CLUSTER_ID;
    const COMMAND_ID: u32 = 0x42;
    const NAME: &'static str = "onWithTimedOff";
    type Response = ();
}
