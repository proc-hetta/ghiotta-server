use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::matter::clusters::{ClusterCommand, WritableAttribute};
use crate::matter::protocol::{AttributePath, EndpointId, NodeId, Status, WsCommand};

#[derive(Debug, Serialize)]
pub struct DeviceCommand<'a, C> {
    pub node_id: NodeId,
    pub endpoint_id: EndpointId,
    pub cluster_id: u32,
    pub command_name: &'static str,
    pub payload: &'a C,
}

impl<'a, C: ClusterCommand> DeviceCommand<'a, C> {
    pub fn new(node_id: NodeId, endpoint_id: EndpointId, payload: &'a C) -> Self {
        Self {
            node_id,
            endpoint_id,
            cluster_id: C::CLUSTER_ID,
            command_name: C::NAME,
            payload,
        }
    }
}

impl<C: ClusterCommand> WsCommand for DeviceCommand<'_, C> {
    const NAME: &'static str = "device_command";
    type Response = C::Response;
}

// Several commands for one node, sent in a single InvokeRequest. The node
// accepts at most its MaxPathsPerInvoke (1 if it doesn't report it).
#[derive(Debug, Serialize)]
pub struct BatchedDeviceCommands {
    pub node_id: NodeId,
    pub commands: Vec<BatchedCommand>,
}

impl WsCommand for BatchedDeviceCommands {
    const NAME: &'static str = "batched_device_commands";
    type Response = Vec<CommandStatus>;
}

// A `Vec` can't hold different command types, so each payload is serialized
// up front.
#[derive(Clone, Debug, Serialize)]
pub struct BatchedCommand {
    pub endpoint_id: EndpointId,
    pub cluster_id: u32,
    pub command_name: &'static str,
    pub payload: Value,
}

impl BatchedCommand {
    /// # Errors
    ///
    /// Returns an error if `command` can't be serialized.
    pub fn new<C: ClusterCommand>(
        endpoint_id: EndpointId,
        command: &C,
    ) -> Result<Self, serde_json::Error> {
        Ok(Self {
            endpoint_id,
            cluster_id: C::CLUSTER_ID,
            command_name: C::NAME,
            payload: serde_json::to_value(command)?,
        })
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct CommandStatus {
    pub status: Status,
    #[serde(default)]
    pub cluster_status: Option<u8>,
}

// The bound replaces serde's default `A: Serialize`: `A` is only a marker type.
#[derive(Serialize)]
#[serde(bound(serialize = ""))]
pub struct WriteAttribute<'a, A: WritableAttribute> {
    pub node_id: NodeId,
    pub attribute_path: AttributePath,
    pub value: &'a A::Value,
}

impl<'a, A: WritableAttribute> WriteAttribute<'a, A> {
    pub fn new(node_id: NodeId, endpoint_id: EndpointId, value: &'a A::Value) -> Self {
        Self {
            node_id,
            attribute_path: AttributePath::of::<A>(endpoint_id),
            value,
        }
    }
}

impl<A: WritableAttribute> WsCommand for WriteAttribute<'_, A> {
    const NAME: &'static str = "write_attribute";
    type Response = Vec<WriteResult>;
}

// One entry per written path, keys as matterjs-server sends them.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WriteResult {
    pub path: Value,
    pub status: Status,
}
