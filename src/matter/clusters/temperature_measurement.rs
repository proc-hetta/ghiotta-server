use crate::matter::clusters::attribute;

pub const CLUSTER_ID: u32 = 0x0402;

// Hundredths of a degree Celsius; `None` when the value is unknown.
attribute!(MeasuredValue, 0x0000, Option<i16>);
