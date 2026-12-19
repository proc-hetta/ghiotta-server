use crate::matter::clusters::attribute;

pub const CLUSTER_ID: u32 = 0x0045;

// What `true` means depends on the device type: contact for a contact sensor,
// water for a leak detector.
attribute!(StateValue, 0x0000, bool);
