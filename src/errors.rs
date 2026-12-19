use aide::OperationOutput;
use axum::response::{IntoResponse, Response};
use diesel::result::DatabaseErrorKind;
use diesel::result::Error::{DatabaseError, NotFound};
use diesel_async::pooled_connection::deadpool::PoolError;
use http::StatusCode;
use problem_details::ProblemDetails;
use tracing::{error, warn};

use crate::devices::DeviceError;
use crate::matter::error::MatterError;
use crate::matter::protocol::{CommissionFailureReason, ErrorCode, Status};

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("API error: {0}")]
    Api(StatusCode),
    #[error("database error: {0}")]
    Diesel(#[from] diesel::result::Error),
    #[error("pool error: {0}")]
    PoolError(#[from] PoolError),
    #[error("matter error: {0}")]
    Matter(#[from] MatterError),
    #[error("device error: {0}")]
    Device(#[from] DeviceError),
    // A request the handler rejects after parsing it, with the reason.
    #[error("invalid request: {0}")]
    InvalidRequest(String),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::Api(status) => *status,
            Self::Diesel(NotFound)
            | Self::Device(DeviceError::NotFound(_) | DeviceError::PresetNotFound(_)) => {
                StatusCode::NOT_FOUND
            }
            Self::Diesel(DatabaseError(DatabaseErrorKind::UniqueViolation, _)) => {
                StatusCode::CONFLICT
            }
            Self::Diesel(e) if is_database_failure(e) => StatusCode::BAD_GATEWAY,
            Self::Diesel(_) | Self::PoolError(_) => StatusCode::INTERNAL_SERVER_ERROR,
            Self::Device(
                DeviceError::Unsupported(_)
                | DeviceError::InvalidValue(_)
                | DeviceError::Offline(_),
            )
            | Self::InvalidRequest(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Device(DeviceError::Unavailable) => StatusCode::SERVICE_UNAVAILABLE,
            Self::Matter(e) | Self::Device(DeviceError::Matter(e)) => matter_error_status(e),
        };
        if status.is_client_error() {
            warn!("{self}");
        } else {
            error!("{self}");
        }
        let problem = ProblemDetails::from_status_code(status);
        match self.detail(status) {
            Some(detail) => problem.with_detail(detail).into_response(),
            None => problem.into_response(),
        }
    }
}

impl ApiError {
    // What the client is told beyond the status. Server errors say nothing
    // more: their details stay in the log.
    fn detail(&self, status: StatusCode) -> Option<String> {
        if !status.is_client_error() {
            return None;
        }
        match self {
            Self::Api(_) | Self::Diesel(NotFound) | Self::PoolError(_) => None,
            // Postgres's message names internal constraints.
            Self::Diesel(_) => Some(String::from("already in use by another entry")),
            Self::Matter(e) => Some(e.to_string()),
            Self::Device(e) => Some(e.to_string()),
            Self::InvalidRequest(message) => Some(message.clone()),
        }
    }
}

/// Whether `e` is a problem of the database itself, which doesn't depend on our
/// code: the connection broke, or the server is out of resources, shutting down
/// or failing internally.
///
/// Everything else is our fault, including errors the database returned
/// because of what we sent it (constraint violations, bad SQL, deadlocks, ...).
fn is_database_failure(e: &diesel::result::Error) -> bool {
    use diesel::result::Error as E;

    match e {
        DatabaseError(kind, info) => match info.sqlstate() {
            // PostgreSQL error classes, see
            // https://www.postgresql.org/docs/current/errcodes-appendix.html
            Some(state) => matches!(
                state.class().as_str(),
                "08" // connection exception
                | "53" // insufficient resources (disk full, out of memory, too many connections)
                | "57" // operator intervention (shutdown, cancellation, statement timeout)
                | "58" // system error (I/O)
                | "XX" // internal error (data or index corruption)
            ),
            // No SQLSTATE: the server never answered, because the connection
            // was closed or the background connection task died.
            None => matches!(
                kind,
                DatabaseErrorKind::ClosedConnection | DatabaseErrorKind::UnableToSendCommand
            ),
        },
        E::BrokenTransactionManager => true,
        E::RollbackErrorOnCommit { commit_error, .. } => is_database_failure(commit_error),
        _ => false,
    }
}

fn matter_error_status(e: &MatterError) -> StatusCode {
    match e {
        MatterError::Disconnected => StatusCode::SERVICE_UNAVAILABLE,
        MatterError::Timeout => StatusCode::GATEWAY_TIMEOUT,
        MatterError::Protocol(_) => StatusCode::INTERNAL_SERVER_ERROR,
        MatterError::Status { status, .. } => device_status(*status),
        MatterError::Server {
            status: Some(status),
            ..
        } if device_status(*status) != StatusCode::BAD_GATEWAY => device_status(*status),
        MatterError::Server {
            reason: Some(reason),
            ..
        } => match reason {
            // No device answered with this code.
            CommissionFailureReason::NotDiscovered => StatusCode::NOT_FOUND,
            // A wrong or malformed code, or a device that isn't certified.
            CommissionFailureReason::PasscodeMismatch
            | CommissionFailureReason::InvalidPayload
            | CommissionFailureReason::AttestationRejected => StatusCode::UNPROCESSABLE_ENTITY,
            CommissionFailureReason::Timeout => StatusCode::GATEWAY_TIMEOUT,
            CommissionFailureReason::Other => StatusCode::BAD_GATEWAY,
        },
        MatterError::Server { code, .. } => match code {
            ErrorCode::NodeNotReady | ErrorCode::NodeNotResolving => {
                StatusCode::SERVICE_UNAVAILABLE
            }
            ErrorCode::NodeNotExists => StatusCode::NOT_FOUND,
            ErrorCode::InvalidArguments | ErrorCode::InvalidCommand => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
            _ => StatusCode::BAD_GATEWAY,
        },
    }
}

fn device_status(status: Status) -> StatusCode {
    match status {
        // The device can't do what was asked: a client error, like an
        // action refused by the `AcceptedCommandList` check.
        Status::ConstraintError
        | Status::UnsupportedCommand
        | Status::UnsupportedCluster
        | Status::UnsupportedEndpoint => StatusCode::UNPROCESSABLE_ENTITY,
        Status::Timeout => StatusCode::GATEWAY_TIMEOUT,
        Status::Busy => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::BAD_GATEWAY,
    }
}

impl OperationOutput for ApiError {
    type Inner = Self;
}
