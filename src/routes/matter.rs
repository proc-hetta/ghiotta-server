use std::net::IpAddr;

use aide::axum::ApiRouter;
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
use crate::db::device_names::{node_device_names, save_names};
use crate::devices::Devices;
use crate::errors::{ApiError, ApiResult};
use crate::extractors::{AdminToken, TokenSession};
use crate::matter::MatterClient;
use crate::matter::commissioning::{PairingCode, RemoveNode, SetThreadDataset, SetWifiCredentials};
use crate::matter::error::MatterError;
use crate::matter::protocol::{ErrorCode, NodeId};
use crate::models::device::DeviceState;
use crate::models::matter_status::MatterStatus;
use crate::node_removal::forget_node;
use crate::openapi::{BY_ID, MATTER, document_commission, problems};
use crate::routes::COMMISSION_NAME_MAX_LEN;
use crate::state::AppState;

#[api_route(GET "/status" with AppState)]
pub async fn get_matter_status(
    _: TokenSession<AdminToken>,
    State(matter): State<MatterClient>,
) -> ApiResult<Json<MatterStatus>> {
    Ok(Json(MatterStatus::from(&*matter.status().borrow())))
}

#[derive(Clone, Debug, Deserialize, Validate, JsonSchema)]
pub struct CommissionRequest {
    /// What kind of code this is decides how the device is looked for:
    /// - a QR payload ("MT:…"): over BLE if the QR code says the device
    ///   supports it, and on the IP network;
    /// - an 11 or 21-digit manual pairing code (dashes and spaces allowed):
    ///   over BLE and on the IP network; also the codes another controller
    ///   shares;
    /// - an 8-digit setup PIN: on the IP network only.
    pub code: String,
    /// Given to the node's devices: as is for one device, as "name 1",
    /// "name 2", … in endpoint order for more.
    #[validate(length(min = 1, max = COMMISSION_NAME_MAX_LEN))]
    pub name: Option<String>,
    /// Stored by matterjs-server and given to the Wi-Fi devices it
    /// commissions over BLE, this time and later.
    #[validate(nested)]
    pub wifi: Option<WifiCredentials>,
    /// A Thread operational dataset, as hex; stored like `wifi`.
    #[validate(length(min = 2))]
    pub thread_dataset: Option<String>,
    /// Only with a setup PIN: the device's address, to skip discovery.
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
    /// The requested name (or a suffixed one) belongs to another device, so
    /// the devices are unnamed; rename them with `PUT /devices/{id}/name`.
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

    let node = matter
        .commission(code, request.ip_address, config.matter_commission_timeout)
        .await?;

    let mut name_conflict = false;
    let mut found = devices.devices_of(&node);
    if let Some(name) = request.name {
        let names = node_device_names(&found, &name);
        // The node is commissioned by now, so a failure leaves it unnamed
        // rather than failing the request. The names can't be checked
        // earlier: they depend on the endpoints, known only now.
        let saved = async {
            let mut db = db_pool.get().await?;
            save_names(&mut db, &names).await?;
            Ok::<_, ApiError>(())
        };
        match saved.await {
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
        .typed_api_route(get_matter_status)
        .typed_api_route(commission)
        .typed_api_route(remove_node)
}
