use crate::matter::clusters::attribute;

pub const CLUSTER_ID: u32 = 0x0403;

// Tenths of a kilopascal, i.e. hectopascals; `None` when the value is unknown.
attribute!(MeasuredValue, 0x0000, Option<i16>);
