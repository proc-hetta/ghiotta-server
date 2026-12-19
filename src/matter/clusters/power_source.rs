use crate::matter::clusters::attribute;

pub const CLUSTER_ID: u32 = 0x002F;

// Half-percent steps, 0–200; `None` when unknown.
attribute!(BatPercentRemaining, 0x000C, Option<u8>);
