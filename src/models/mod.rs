pub mod authorized_device;
pub mod preset;
pub mod smart_device;

use crate::devices::DeviceId;
use crate::matter::protocol::{EndpointId, NodeId};

// Matter node ids are `u64`; a `bigint` column holds the same 64 bits as an
// `i64`, so ids above `i64::MAX` (e.g. test nodes) fit.
#[must_use]
pub fn node_id_column(node_id: NodeId) -> i64 {
    node_id.0.cast_signed()
}

#[must_use]
pub fn device_columns(id: DeviceId) -> (i64, i32) {
    (node_id_column(id.node_id), i32::from(id.endpoint_id.0))
}

// `None` for an endpoint outside 0-65535, which the tables don't allow.
#[must_use]
pub fn device_id(node_id: i64, endpoint_id: i32) -> Option<DeviceId> {
    Some(DeviceId {
        node_id: NodeId(node_id.cast_unsigned()),
        endpoint_id: EndpointId(u16::try_from(endpoint_id).ok()?),
    })
}
