use num_enum::FromPrimitive;
use serde::{Deserialize, Serialize};

use crate::matter::clusters::{attribute, command};

pub const CLUSTER_ID: u32 = 0x0102;

#[derive(Clone, Copy, Debug, PartialEq, Eq, FromPrimitive)]
#[repr(u8)]
pub enum MovementStatus {
    Stopped = 0,
    Opening = 1,
    Closing = 2,
    #[num_enum(catch_all)]
    Other(u8),
}

// Three 2-bit `MovementStatus` fields: global, lift and tilt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OperationalStatusBitmap(pub u8);

impl OperationalStatusBitmap {
    #[must_use]
    pub fn global(self) -> MovementStatus {
        MovementStatus::from(self.0 & 0b11)
    }
}

// Positions are in hundredths of a percent, 0 = fully open, 10000 = fully
// closed; `None` while unknown, e.g. before the first calibration.
attribute!(OperationalStatus, 0x000A, OperationalStatusBitmap);
attribute!(TargetPositionLiftPercent100ths, 0x000B, Option<u16>);
attribute!(CurrentPositionLiftPercent100ths, 0x000E, Option<u16>);
attribute!(CurrentPositionTiltPercent100ths, 0x000F, Option<u16>);

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct UpOrOpen {}

command!(UpOrOpen, 0x00, "upOrOpen");

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct DownOrClose {}

command!(DownOrClose, 0x01, "downOrClose");

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct StopMotion {}

command!(StopMotion, 0x02, "stopMotion");

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoToLiftPercentage {
    pub lift_percent100ths_value: u16,
}

command!(GoToLiftPercentage, 0x05, "goToLiftPercentage");

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoToTiltPercentage {
    pub tilt_percent100ths_value: u16,
}

command!(GoToTiltPercentage, 0x08, "goToTiltPercentage");
