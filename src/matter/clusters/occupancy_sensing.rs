use bitflags::bitflags;
use serde::{Deserialize, Serialize};

use crate::matter::clusters::attribute;

pub const CLUSTER_ID: u32 = 0x0406;

bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(from = "u8", into = "u8")]
    pub struct OccupancyBitmap: u8 {
        const OCCUPIED = 1 << 0;
    }
}

impl From<u8> for OccupancyBitmap {
    fn from(bits: u8) -> Self {
        Self::from_bits_retain(bits)
    }
}

impl From<OccupancyBitmap> for u8 {
    fn from(bitmap: OccupancyBitmap) -> Self {
        bitmap.bits()
    }
}

attribute!(Occupancy, 0x0000, OccupancyBitmap);
