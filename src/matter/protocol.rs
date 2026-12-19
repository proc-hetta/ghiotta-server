use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;

use derive_more::Display;
use num_enum::FromPrimitive;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_with::{
    DeserializeFromStr, DisplayFromStr, InspectError, SerializeDisplay, VecSkipError, serde_as,
};
use strum::VariantNames;
use tracing::warn;

use crate::matter::clusters::{ACCEPTED_COMMAND_LIST_ID, ClusterAttribute, ClusterCommand};

pub const SCHEMA_VERSION: u32 = 15;
pub const MIN_SERVER_SCHEMA_VERSION: u32 = 11;

pub trait WsCommand: Serialize + Sync {
    const NAME: &'static str;
    type Response: DeserializeOwned;
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct StartListening;

impl WsCommand for StartListening {
    const NAME: &'static str = "start_listening";
    type Response = Nodes;
}

// The nodes that parse: one that doesn't is logged and left out, instead of
// failing the whole list and with it the connection.
#[serde_as]
#[derive(Debug, Deserialize)]
#[serde(transparent)]
pub struct Nodes(#[serde_as(as = "VecSkipError<_, LogSkippedNode>")] pub Vec<MatterNode>);

struct LogSkippedNode;

impl InspectError for LogSkippedNode {
    fn inspect_error(error: impl serde::de::Error) {
        warn!("Skipping a node matterjs-server sent: {error}");
    }
}

#[serde_as]
#[derive(Debug, Serialize)]
pub struct Request<'a, C> {
    #[serde_as(as = "DisplayFromStr")]
    pub message_id: u64,
    pub command: &'static str,
    pub args: &'a C,
}

impl<'a, C: WsCommand> Request<'a, C> {
    pub fn new(message_id: u64, args: &'a C) -> Self {
        Self {
            message_id,
            command: C::NAME,
            args,
        }
    }
}

// Frames have no type tag, so serde tries the variants in order and the order
// matters: `Error` before `Success` (an error frame also has a `message_id`),
// `Event` before `UnknownEvent`. Trade-off: a frame whose data doesn't match
// its type falls through to a later variant instead of failing, e.g. a known
// event with malformed data becomes `UnknownEvent`.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Incoming {
    Error(ErrorResponse),
    Success(SuccessResponse),
    Event(MatterEvent),
    UnknownEvent { event: String },
    ServerInfo(ServerInfo),
}

// `deny_unknown_fields` keeps an error frame that failed to parse as `Error`
// (e.g. a malformed field) from matching here and passing as a success.
#[serde_as]
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuccessResponse {
    #[serde_as(as = "DisplayFromStr")]
    pub message_id: u64,
    #[serde(default)]
    pub result: Value,
}

#[serde_as]
#[derive(Clone, Debug, Deserialize)]
pub struct ErrorResponse {
    #[serde_as(as = "DisplayFromStr")]
    pub message_id: u64,
    pub error_code: ErrorCode,
    #[serde(default)]
    pub details: Option<String>,
    #[serde(default)]
    pub status: Option<Status>,
    #[serde(default)]
    pub cluster_status: Option<u8>,
    // Set when commissioning fails.
    #[serde(default)]
    pub reason: Option<CommissionFailureReason>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CommissionFailureReason {
    NotDiscovered,
    PasscodeMismatch,
    InvalidPayload,
    AttestationRejected,
    Timeout,
    #[serde(other)]
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, FromPrimitive, Deserialize)]
#[serde(from = "i32")]
#[repr(i32)]
pub enum ErrorCode {
    UnknownError = 0,
    NodeCommissionFailed = 1,
    NodeInterviewFailed = 2,
    NodeNotReady = 3,
    NodeNotResolving = 4,
    NodeNotExists = 5,
    VersionMismatch = 6,
    SdkStackError = 7,
    InvalidArguments = 8,
    InvalidCommand = 9,
    UpdateCheckError = 10,
    UpdateError = 11,
    IcdMultiAdmin = 100,
    OtaUploadError = 101,
    CameraStreamIncompatible = 102,
    CameraResourceExhausted = 103,
    CameraStreamInUse = 104,
    CameraNotSupported = 105,
    CameraPrivacyMode = 106,
    #[num_enum(catch_all)]
    Other(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, FromPrimitive, Deserialize)]
#[serde(from = "u8")]
#[repr(u8)]
pub enum Status {
    Success = 0,
    Failure = 1,
    InvalidSubscription = 125,
    UnsupportedAccess = 126,
    UnsupportedEndpoint = 127,
    InvalidAction = 128,
    UnsupportedCommand = 129,
    InvalidCommand = 133,
    UnsupportedAttribute = 134,
    ConstraintError = 135,
    UnsupportedWrite = 136,
    ResourceExhausted = 137,
    NotFound = 139,
    InvalidDataType = 141,
    DataVersionMismatch = 146,
    Timeout = 148,
    Busy = 156,
    UnsupportedCluster = 195,
    NeedsTimedInteraction = 198,
    InvalidInState = 203,
    NoCommandResponse = 204,
    #[num_enum(catch_all)]
    Other(u8),
}

#[derive(Clone, Debug, Deserialize)]
pub struct ServerInfo {
    pub schema_version: u32,
    pub min_supported_schema_version: u32,
    #[serde(default)]
    pub sdk_version: Option<String>,
    #[serde(default)]
    pub fabric_id: Option<u64>,
    #[serde(default)]
    pub compressed_fabric_id: Option<u64>,
    #[serde(default)]
    pub wifi_credentials_set: bool,
    #[serde(default)]
    pub thread_credentials_set: bool,
    #[serde(default)]
    pub bluetooth_enabled: bool,
}

impl ServerInfo {
    #[must_use]
    pub fn is_compatible(&self) -> bool {
        self.schema_version >= MIN_SERVER_SCHEMA_VERSION
            && self.min_supported_schema_version <= SCHEMA_VERSION
    }
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Display,
)]
#[serde(transparent)]
pub struct NodeId(pub u64);

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Display,
)]
#[serde(transparent)]
pub struct EndpointId(pub u16);

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, SerializeDisplay, DeserializeFromStr,
)]
pub struct AttributePath {
    pub endpoint_id: EndpointId,
    pub cluster_id: u32,
    pub attribute_id: u32,
}

impl AttributePath {
    #[must_use]
    pub const fn new(endpoint_id: EndpointId, cluster_id: u32, attribute_id: u32) -> Self {
        Self {
            endpoint_id,
            cluster_id,
            attribute_id,
        }
    }

    #[must_use]
    pub const fn of<A: ClusterAttribute>(endpoint_id: EndpointId) -> Self {
        Self::new(endpoint_id, A::CLUSTER_ID, A::ATTRIBUTE_ID)
    }
}

impl fmt::Display for AttributePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}/{}/{}",
            self.endpoint_id, self.cluster_id, self.attribute_id
        )
    }
}

#[derive(Debug, thiserror::Error)]
#[error("invalid attribute path {0:?}, expected \"endpoint/cluster/attribute\"")]
pub struct ParseAttributePathError(String);

impl FromStr for AttributePath {
    type Err = ParseAttributePathError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let error = || ParseAttributePathError(s.to_owned());
        let mut parts = s.split('/');
        let mut next = || parts.next().ok_or_else(error);
        let endpoint_id = EndpointId(next()?.parse().map_err(|_| error())?);
        let cluster_id = next()?.parse().map_err(|_| error())?;
        let attribute_id = next()?.parse().map_err(|_| error())?;
        if parts.next().is_some() {
            return Err(error());
        }
        Ok(Self::new(endpoint_id, cluster_id, attribute_id))
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct MatterNode {
    pub node_id: NodeId,
    #[serde(default)]
    pub date_commissioned: Option<String>,
    #[serde(default)]
    pub last_interview: Option<String>,
    #[serde(default)]
    pub interview_version: u32,
    pub available: bool,
    #[serde(default)]
    pub is_bridge: bool,
    pub attributes: HashMap<AttributePath, Value>,
}

impl MatterNode {
    /// # Errors
    ///
    /// Returns an error if the attribute's value doesn't match `A::Value`.
    pub fn attribute<A: ClusterAttribute>(
        &self,
        endpoint_id: EndpointId,
    ) -> Result<Option<A::Value>, serde_json::Error> {
        self.attributes
            .get(&AttributePath::of::<A>(endpoint_id))
            .map(A::Value::deserialize)
            .transpose()
    }

    /// Whether the endpoint lists `C` in its cluster's `AcceptedCommandList`;
    /// `None` if it doesn't report the list.
    ///
    /// # Errors
    ///
    /// Returns an error if the list isn't a list of command ids.
    pub fn accepts<C: ClusterCommand>(
        &self,
        endpoint_id: EndpointId,
    ) -> Result<Option<bool>, serde_json::Error> {
        let path = AttributePath::new(endpoint_id, C::CLUSTER_ID, ACCEPTED_COMMAND_LIST_ID);
        self.attributes
            .get(&path)
            .map(|list| Vec::<u32>::deserialize(list).map(|ids| ids.contains(&C::COMMAND_ID)))
            .transpose()
    }
}

// Unknown events are caught by `Incoming::UnknownEvent`, not here: with
// adjacent tagging, `#[serde(other)]` only works on a unit variant and reads
// `data` as `()`, so an unknown event with data (e.g.
// `{"event":"network_topology_updated","data":{...}}`) would fail with
// "invalid type: map, expected unit variant".
#[derive(Clone, Debug, Deserialize, VariantNames)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum MatterEvent {
    NodeAdded(MatterNode),
    NodeUpdated(MatterNode),
    NodeRemoved(NodeId),
    AttributeUpdated(AttributeUpdate),
    EndpointAdded(EndpointRef),
    EndpointRemoved(EndpointRef),
    NodeEvent(NodeEvent),
    ServerInfoUpdated(ServerInfo),
    // `data` is `{}`, which a unit variant would reject.
    ServerShutdown(IgnoredAny),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(from = "(NodeId, AttributePath, Value)")]
pub struct AttributeUpdate {
    pub node_id: NodeId,
    pub path: AttributePath,
    pub value: Value,
}

impl From<(NodeId, AttributePath, Value)> for AttributeUpdate {
    fn from((node_id, path, value): (NodeId, AttributePath, Value)) -> Self {
        Self {
            node_id,
            path,
            value,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct EndpointRef {
    pub node_id: NodeId,
    pub endpoint_id: EndpointId,
}

#[derive(Clone, Debug, Deserialize)]
pub struct NodeEvent {
    pub node_id: NodeId,
    pub endpoint_id: EndpointId,
    pub cluster_id: u32,
    pub event_id: u32,
    pub event_number: u64,
    pub priority: u8,
    pub timestamp: u64,
    pub timestamp_type: u8,
    #[serde(default)]
    pub data: Value,
}
