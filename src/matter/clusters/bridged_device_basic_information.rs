use crate::matter::clusters::attribute;

pub const CLUSTER_ID: u32 = 0x0039;

// On the endpoint of a device behind a bridge: whether the bridge can reach
// it.
attribute!(Reachable, 0x0011, bool);
