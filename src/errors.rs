use aide::OperationOutput;
use axum::response::{IntoResponse, Response};
use diesel::result::DatabaseErrorKind;
use diesel::result::Error::{DatabaseError, NotFound};
use diesel_async::pooled_connection::deadpool::PoolError;
use http::StatusCode;

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("API error: {0}")]
    Api(StatusCode),
    #[error("database error: {0}")]
    Diesel(#[from] diesel::result::Error),
    #[error("pool error: {0}")]
    PoolError(#[from] PoolError),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::Api(status) => *status,
            Self::Diesel(NotFound) => StatusCode::NOT_FOUND,
            Self::Diesel(DatabaseError(DatabaseErrorKind::UniqueViolation, _)) => StatusCode::CONFLICT,
            Self::Diesel(e) if is_database_failure(e) => StatusCode::BAD_GATEWAY,
            Self::Diesel(_) | Self::PoolError(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        if status.is_client_error() {
            warn!("{self}");
        } else {
            error!("{self}");
        }
        status.into_response()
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

impl OperationOutput for ApiError {
    type Inner = Self;
}
