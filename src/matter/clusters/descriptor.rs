use serde::{Deserialize, Serialize};

use crate::matter::clusters::attribute;
use crate::matter::device_types::DeviceType;
use crate::matter::protocol::EndpointId;

pub const CLUSTER_ID: u32 = 0x001D;

// Structs in node data are keyed by field tag, not by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceTypeStruct {
    #[serde(rename = "0")]
    pub device_type: DeviceType,
    #[serde(rename = "1")]
    pub revision: u16,
}

attribute!(DeviceTypeList, 0x0000, Vec<DeviceTypeStruct>);
attribute!(PartsList, 0x0003, Vec<EndpointId>);
