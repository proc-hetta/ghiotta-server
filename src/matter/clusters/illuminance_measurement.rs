use crate::matter::clusters::attribute;

pub const CLUSTER_ID: u32 = 0x0400;

// 10000 × log10(lux) + 1; 0 means too dark to measure, `None` unknown.
attribute!(MeasuredValue, 0x0000, Option<u16>);
