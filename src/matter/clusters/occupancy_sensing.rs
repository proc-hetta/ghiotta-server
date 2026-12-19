use bitflags::bitflags;
use serde::{Deserialize, Serialize};

use crate::matter::clusters::{attribute, numeric_bitmap};

pub const CLUSTER_ID: u32 = 0x0406;

bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(from = "u8", into = "u8")]
    pub struct OccupancyBitmap: u8 {
        const OCCUPIED = 1 << 0;
    }
}

numeric_bitmap!(OccupancyBitmap);

attribute!(Occupancy, 0x0000, OccupancyBitmap);
