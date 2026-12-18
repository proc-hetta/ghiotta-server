use std::time::Duration;

use num_enum::IntoPrimitive;
use serde::Serialize;

use crate::matter::clusters::{ClusterCommand, attribute, seconds};

pub const CLUSTER_ID: u32 = 0x0003;

// Seconds left to identify; zero when not identifying.
attribute!(IdentifyTime, 0x0000, u16, writable);

#[derive(Clone, Copy, Debug, PartialEq, Eq, IntoPrimitive, Serialize)]
#[serde(into = "u8")]
#[repr(u8)]
pub enum EffectIdentifierEnum {
    Blink = 0,
    Breathe = 1,
    Okay = 2,
    ChannelChange = 11,
    FinishEffect = 254,
    StopEffect = 255,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, IntoPrimitive, Serialize)]
#[serde(into = "u8")]
#[repr(u8)]
pub enum EffectVariantEnum {
    #[default]
    Default = 0,
}

// Sent in whole seconds; zero stops identifying.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Identify {
    #[serde(serialize_with = "seconds")]
    pub identify_time: Duration,
}

impl ClusterCommand for Identify {
    const CLUSTER_ID: u32 = CLUSTER_ID;
    const COMMAND_ID: u32 = 0x00;
    const NAME: &'static str = "identify";
    type Response = ();
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerEffect {
    pub effect_identifier: EffectIdentifierEnum,
    pub effect_variant: EffectVariantEnum,
}

impl ClusterCommand for TriggerEffect {
    const CLUSTER_ID: u32 = CLUSTER_ID;
    const COMMAND_ID: u32 = 0x40;
    const NAME: &'static str = "triggerEffect";
    type Response = ();
}
