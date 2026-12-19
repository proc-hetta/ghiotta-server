use crate::matter::clusters::attribute;

pub const CLUSTER_ID: u32 = 0x0405;

// Hundredths of a percent, 0–10000; `None` when the value is unknown.
attribute!(MeasuredValue, 0x0000, Option<u16>);
