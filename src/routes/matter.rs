use aide::axum::ApiRouter;
use axum::Json;
use axum::extract::State;
use axum_typed_routing::{TypedApiRouter, api_route};
use schemars::JsonSchema;
use serde::Serialize;

use crate::extractors::{AdminToken, TokenSession};
use crate::matter::protocol::ServerInfo;
use crate::matter::{ConnectionStatus, MatterClient};
use crate::{ApiResult, AppState};

#[derive(Clone, Copy, Debug, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MatterConnectionState {
    Connecting,
    Connected,
    Disconnected,
    Incompatible,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct MatterServerInfo {
    pub schema_version: u32,
    pub min_supported_schema_version: u32,
    pub sdk_version: Option<String>,
    // 64-bit ids as hex strings: JSON numbers above 2^53 lose precision in
    // JavaScript clients.
    pub fabric_id: Option<String>,
    pub compressed_fabric_id: Option<String>,
    pub wifi_credentials_set: bool,
    pub thread_credentials_set: bool,
    pub bluetooth_enabled: bool,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct MatterStatus {
    pub state: MatterConnectionState,
    // Why the last connection attempt failed, while disconnected.
    pub reason: Option<String>,
    // Set while connected or incompatible.
    pub server: Option<MatterServerInfo>,
}

impl From<&ServerInfo> for MatterServerInfo {
    fn from(info: &ServerInfo) -> Self {
        Self {
            schema_version: info.schema_version,
            min_supported_schema_version: info.min_supported_schema_version,
            sdk_version: info.sdk_version.clone(),
            fabric_id: info.fabric_id.map(|id| format!("{id:016X}")),
            compressed_fabric_id: info.compressed_fabric_id.map(|id| format!("{id:016X}")),
            wifi_credentials_set: info.wifi_credentials_set,
            thread_credentials_set: info.thread_credentials_set,
            bluetooth_enabled: info.bluetooth_enabled,
        }
    }
}

impl From<&ConnectionStatus> for MatterStatus {
    fn from(status: &ConnectionStatus) -> Self {
        let (state, reason, server) = match status {
            ConnectionStatus::Connecting => (MatterConnectionState::Connecting, None, None),
            ConnectionStatus::Connected(info) => {
                (MatterConnectionState::Connected, None, Some(info.into()))
            }
            ConnectionStatus::Disconnected(reason) => (
                MatterConnectionState::Disconnected,
                Some(reason.clone()),
                None,
            ),
            ConnectionStatus::Incompatible(info) => {
                (MatterConnectionState::Incompatible, None, Some(info.into()))
            }
        };
        Self {
            state,
            reason,
            server,
        }
    }
}

#[api_route(GET "/status" with AppState)]
#[expect(
    clippy::unused_async,
    reason = "#[api_route] requires an async handler"
)]
pub async fn get_matter_status(
    _: TokenSession<AdminToken>,
    State(matter): State<MatterClient>,
) -> ApiResult<Json<MatterStatus>> {
    Ok(Json(MatterStatus::from(&*matter.status().borrow())))
}

pub fn router() -> ApiRouter<AppState> {
    ApiRouter::new().typed_api_route(get_matter_status)
}
