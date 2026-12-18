use crate::matter::clusters::attribute;

pub const CLUSTER_ID: u32 = 0x0008;

// Levels are 0–254, between `MinLevel` and `MaxLevel`.
attribute!(CurrentLevel, 0x0000, Option<u8>);
attribute!(MinLevel, 0x0002, u8);
attribute!(MaxLevel, 0x0003, u8);
