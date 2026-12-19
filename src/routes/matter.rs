use std::net::IpAddr;
use std::time::Duration;

use aide::axum::ApiRouter;
use aide::openapi::ReferenceOr;
use aide::transform::TransformOperation;
use axum::Json;
use axum::extract::State;
use axum::response::NoContent;
use axum_typed_routing::{TypedApiRouter, api_route};
use axum_valid::Valid;
use diesel::result::DatabaseErrorKind;
use diesel::result::Error::DatabaseError;
use http::StatusCode;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tracing::warn;
use validator::Validate;

use crate::config::AppConfig;
use crate::db::PgPool;
use crate::db::device_names::{DeviceNameRow, save_names};
use crate::devices::Devices;
use crate::errors::{ApiError, ApiResult, BODY, BY_ID, MATTER, NOT_DISCOVERED, problems};
use crate::extractors::{AdminToken, TokenSession};
use crate::matter::commissioning::{
    CommissionOnNetwork, CommissionWithCode, OnboardingPayload, PairingCode,
    ParseOnboardingPayload, QrPayload, RemoveNode, SetThreadDataset, SetWifiCredentials,
};
use crate::matter::error::MatterError;
use crate::matter::protocol::{ErrorCode, MatterNode, NodeId, ServerInfo};
use crate::matter::{ConnectionStatus, MatterClient};
use crate::models::device::DeviceState;
use crate::removal::forget_node;
use crate::routes::COMMISSION_NAME_MAX_LEN;
use crate::state::AppState;

// After discovery the device still has to be paired and interviewed.
const COMMISSION_MARGIN: Duration = Duration::from_secs(60);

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
pub async fn status(
    _: TokenSession<AdminToken>,
    State(matter): State<MatterClient>,
) -> ApiResult<Json<MatterStatus>> {
    Ok(Json(MatterStatus::from(&*matter.status().borrow())))
}

#[derive(Clone, Debug, Deserialize, Validate, JsonSchema)]
pub struct CommissionRequest {
    // What kind of code this is decides how the device is looked for:
    // - a QR payload ("MT:…"): over BLE if the QR code says the device
    //   supports it, and on the IP network;
    // - an 11 or 21-digit manual pairing code (dashes and spaces allowed):
    //   over BLE and on the IP network; also the codes another controller
    //   shares;
    // - an 8-digit setup PIN: on the IP network only.
    pub code: String,
    // Given to the node's devices: as is for one device, as "name 1",
    // "name 2", … in endpoint order for more.
    #[validate(length(min = 1, max = COMMISSION_NAME_MAX_LEN))]
    pub name: Option<String>,
    // Stored by matterjs-server and given to the Wi-Fi devices it
    // commissions over BLE, this time and later.
    #[validate(nested)]
    pub wifi: Option<WifiCredentials>,
    // A Thread operational dataset, as hex; stored like `wifi`.
    #[validate(length(min = 2))]
    pub thread_dataset: Option<String>,
    // Only with a setup PIN: the device's address, to skip discovery.
    pub ip_address: Option<IpAddr>,
}

#[derive(Clone, Debug, Deserialize, Validate, JsonSchema)]
pub struct WifiCredentials {
    #[validate(length(min = 1, max = 32))]
    pub ssid: String,
    pub password: String,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct CommissionedNode {
    pub node_id: u64,
    pub devices: Vec<DeviceState>,
    // The requested name (or a suffixed one) belongs to another device, so
    // the devices are unnamed; rename them with `PUT /devices/{id}/name`.
    pub name_conflict: bool,
}

// Can take minutes: the device is looked for for up to
// `matter_commission_timeout`. The database connection is taken only
// afterwards, so slow commissionings don't hold the pool.
#[api_route(POST "/commission" with AppState { responses: { 201: Json<CommissionedNode> }, transform: |op| document_commission(op) })]
pub async fn commission(
    _: TokenSession<AdminToken>,
    State(db_pool): State<PgPool>,
    State(matter): State<MatterClient>,
    State(devices): State<Devices>,
    State(config): State<AppConfig>,
    Valid(Json(request)): Valid<Json<CommissionRequest>>,
) -> ApiResult<(StatusCode, Json<CommissionedNode>)> {
    let invalid = |message: &str| ApiError::InvalidRequest(String::from(message));
    let code = PairingCode::parse(&request.code).ok_or_else(|| {
        invalid("code must be a QR payload, an 11 or 21-digit pairing code or an 8-digit setup PIN")
    })?;
    if request.ip_address.is_some() && !matches!(code, PairingCode::SetupPin(_)) {
        return Err(invalid("ip_address can only be given with a setup PIN"));
    }

    if let Some(wifi) = request.wifi {
        matter
            .call(&SetWifiCredentials {
                ssid: wifi.ssid,
                credentials: wifi.password,
            })
            .await?;
    }
    if let Some(dataset) = request.thread_dataset {
        matter.call(&SetThreadDataset { dataset }).await?;
    }

    let discovery_timeout_s = Some(config.matter_commission_timeout.as_secs());
    let timeout = config.matter_commission_timeout + COMMISSION_MARGIN;
    let node: MatterNode = match code {
        PairingCode::Qr(code) => {
            let payload = matter
                .call(&ParseOnboardingPayload { code: code.clone() })
                .await?;
            // Looking over BLE for a device that isn't there would only
            // slow discovery down.
            let ble = match payload {
                OnboardingPayload::Qr { payloads } => {
                    payloads.iter().any(QrPayload::advertises_ble)
                }
                OnboardingPayload::Manual {} => true,
            };
            let command = CommissionWithCode {
                code,
                network_only: !ble,
                discovery_timeout_s,
            };
            matter.call_with_timeout(&command, timeout).await?
        }
        PairingCode::Manual(code) => {
            let command = CommissionWithCode {
                code,
                network_only: false,
                discovery_timeout_s,
            };
            matter.call_with_timeout(&command, timeout).await?
        }
        PairingCode::SetupPin(setup_pin_code) => {
            let command = CommissionOnNetwork {
                setup_pin_code,
                ip_addr: request.ip_address.map(|ip| ip.to_string()),
                discovery_timeout_s,
            };
            matter.call_with_timeout(&command, timeout).await?
        }
    };

    let mut name_conflict = false;
    let mut found = devices.devices_of(&node);
    if let Some(name) = request.name {
        let names: Vec<DeviceNameRow> = if let [device] = found.as_slice() {
            vec![DeviceNameRow::new(device.id, name)]
        } else {
            (1..)
                .zip(&found)
                .map(|(i, device)| DeviceNameRow::new(device.id, format!("{name} {i}")))
                .collect()
        };
        // The node is commissioned by now, so a failure leaves it unnamed
        // rather than failing the request. The names can't be checked
        // earlier: they depend on the endpoints, known only now.
        match save_new_names(&db_pool, &names).await {
            Ok(()) => {
                devices.set_names(
                    names
                        .into_iter()
                        .filter_map(|row| Some((row.id()?, row.name))),
                );
                found = devices.devices_of(&node);
            }
            Err(ApiError::Diesel(DatabaseError(DatabaseErrorKind::UniqueViolation, _))) => {
                name_conflict = true;
            }
            Err(e) => warn!("Couldn't name the devices of node {}: {e}", node.node_id),
        }
    }

    Ok((
        StatusCode::CREATED,
        Json(CommissionedNode {
            node_id: node.node_id.0,
            name_conflict,
            devices: found,
        }),
    ))
}

// Its 404 isn't about a path id, as elsewhere.
fn document_commission(op: TransformOperation<'_>) -> TransformOperation<'_> {
    let mut op = problems(op, &[BODY, NOT_DISCOVERED, MATTER]);
    let not_found = op.inner_mut().responses.as_mut().and_then(|responses| {
        responses
            .responses
            .get_mut(&aide::openapi::StatusCode::Code(404))
    });
    if let Some(ReferenceOr::Item(response)) = not_found {
        response.description = String::from("No device answered with this code");
    }
    op
}

async fn save_new_names(db_pool: &PgPool, names: &[DeviceNameRow]) -> ApiResult<()> {
    let mut db = db_pool.get().await?;
    save_names(&mut db, names).await?;
    Ok(())
}

// Decommissions the node (it leaves our fabric), forgets its names and
// takes its devices out of the presets, deleting the presets left empty. A
// node matterjs-server doesn't know is still cleaned up here, so a removal
// whose cleanup failed can be retried; it is a 404 only if there was nothing
// to clean up either.
#[api_route(DELETE "/nodes/{node_id}" with AppState { transform: |op| problems(op, &[BY_ID, MATTER]) })]
pub async fn remove_node(
    node_id: u64,
    _: TokenSession<AdminToken>,
    State(db_pool): State<PgPool>,
    State(matter): State<MatterClient>,
    State(devices): State<Devices>,
) -> ApiResult<NoContent> {
    let node_id = NodeId(node_id);
    let unknown = match matter.call(&RemoveNode { node_id }).await {
        Ok(_) => None,
        Err(
            e @ MatterError::Server {
                code: ErrorCode::NodeNotExists,
                ..
            },
        ) => Some(e),
        Err(e) => return Err(e.into()),
    };
    // matterjs-server's `node_removed` has the node forgotten too; whichever
    // comes second finds nothing left.
    let deleted = forget_node(&db_pool, &devices, node_id).await?;
    match unknown {
        Some(e) if deleted == 0 => Err(e.into()),
        _ => Ok(NoContent),
    }
}

pub fn router() -> ApiRouter<AppState> {
    ApiRouter::new()
        .typed_api_route(status)
        .typed_api_route(commission)
        .typed_api_route(remove_node)
}
