use aide::OperationOutput;
use aide::generate::GenContext;
use aide::openapi::{MediaType, Operation, ReferenceOr, Response as ResponseDoc, SchemaObject};
use aide::transform::TransformOperation;
use axum::body::to_bytes;
use axum::response::{IntoResponse, Response};
use deadpool::managed::TimeoutType;
use diesel::result::DatabaseErrorKind;
use diesel::result::Error::{DatabaseError, NotFound};
use diesel_async::pooled_connection::deadpool::PoolError;
use http::HeaderValue;
use http::StatusCode;
use http::header::{CONTENT_LENGTH, CONTENT_TYPE, WWW_AUTHENTICATE};
use indexmap::IndexMap;
use problem_details::ProblemDetails;
use schemars::JsonSchema;
use tracing::{error, warn};

use crate::devices::error::{DeviceError, DeviceErrorKind};
use crate::matter::error::MatterError;
use crate::matter::protocol::ErrorCode;

pub type ApiResult<T> = Result<T, ApiError>;

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("API error: {0}")]
    Status(StatusCode),
    #[error("database error: {0}")]
    Diesel(#[from] diesel::result::Error),
    #[error("pool error: {0}")]
    Pool(#[from] PoolError),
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
            Self::Status(status) => *status,
            Self::Diesel(NotFound)
            | Self::Device(DeviceError::NotFound(_) | DeviceError::PresetNotFound(_)) => {
                StatusCode::NOT_FOUND
            }
            Self::Diesel(DatabaseError(DatabaseErrorKind::UniqueViolation, _)) => {
                StatusCode::CONFLICT
            }
            Self::Diesel(e) if is_database_failure(e) => StatusCode::BAD_GATEWAY,
            Self::Diesel(_) => StatusCode::INTERNAL_SERVER_ERROR,
            Self::Pool(e) => pool_error_status(e),
            Self::Device(
                DeviceError::Unsupported(_)
                | DeviceError::InvalidValue(_)
                | DeviceError::NotRestorable(_)
                | DeviceError::Offline(_),
            )
            | Self::InvalidRequest(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Device(DeviceError::Unavailable | DeviceError::Unreachable(_)) => {
                StatusCode::SERVICE_UNAVAILABLE
            }
            Self::Matter(e) | Self::Device(DeviceError::Matter(e)) => matter_error_status(e),
        };
        if status.is_client_error() {
            warn!("{self}");
        } else {
            error!("{self}");
        }
        let problem = ProblemDetails::from_status_code(status);
        let mut response = match self.detail(status) {
            Some(detail) => problem.with_detail(detail).into_response(),
            None => problem.into_response(),
        };
        // Required on a 401: says which scheme to authenticate with.
        if status == StatusCode::UNAUTHORIZED {
            response
                .headers_mut()
                .insert(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        response
    }
}

// Largest plain-text error body read to become the problem's detail.
const MAX_PLAIN_ERROR_LEN: usize = 64 * 1024;

// Error responses that don't come from `ApiError` (axum's and the
// validator's rejections, unknown routes, wrong methods) get the same
// problem+json body. A client error keeps its message as the detail; a server
// error's message only goes to the log. Other headers, like `Allow`, are kept.
pub(crate) async fn problem_for_plain_errors(response: Response) -> Response {
    let status = response.status();
    let is_problem = response
        .headers()
        .get(CONTENT_TYPE)
        .is_some_and(|value| value.as_bytes().starts_with(b"application/problem+json"));
    if is_problem || !(status.is_client_error() || status.is_server_error()) {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let message = to_bytes(body, MAX_PLAIN_ERROR_LEN)
        .await
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned())
        .filter(|message| !message.is_empty());
    let problem = ProblemDetails::from_status_code(status);
    let problem = match message {
        Some(message) if status.is_client_error() => {
            warn!("{status}: {message}");
            problem.with_detail(message)
        }
        Some(message) => {
            error!("{status}: {message}");
            problem
        }
        None => problem,
    };
    let (problem_parts, problem_body) = problem.into_response().into_parts();
    parts.headers.remove(CONTENT_LENGTH);
    // Replaces the content type.
    parts.headers.extend(problem_parts.headers);
    Response::from_parts(parts, problem_body)
}

impl ApiError {
    // What the client is told beyond the status. Server errors say nothing
    // more: their details stay in the log.
    fn detail(&self, status: StatusCode) -> Option<String> {
        if !status.is_client_error() {
            return None;
        }
        match self {
            // Postgres's message names internal constraints.
            Self::Diesel(DatabaseError(DatabaseErrorKind::UniqueViolation, _)) => {
                Some(String::from("already in use by another entry"))
            }
            Self::Status(_) | Self::Diesel(_) | Self::Pool(_) => None,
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

// Like `is_database_failure`: a database that can't be reached is a 502. All
// connections in use means we are busy, a 503; the rest is our setup's fault.
fn pool_error_status(e: &PoolError) -> StatusCode {
    match e {
        PoolError::Timeout(TimeoutType::Wait) => StatusCode::SERVICE_UNAVAILABLE,
        PoolError::Timeout(TimeoutType::Create | TimeoutType::Recycle) | PoolError::Backend(_) => {
            StatusCode::BAD_GATEWAY
        }
        PoolError::Closed | PoolError::NoRuntimeSpecified | PoolError::PostCreateHook(_) => {
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

fn matter_error_status(e: &MatterError) -> StatusCode {
    let kind = DeviceErrorKind::from(e);
    // A request we built badly, or an answer that doesn't match our types:
    // our bug, not the device's or the server's.
    let ours = matches!(
        e,
        MatterError::Protocol(_)
            | MatterError::Server {
                code: ErrorCode::InvalidArguments | ErrorCode::InvalidCommand,
                reason: None,
                ..
            }
    );
    if ours && kind == DeviceErrorKind::Failed {
        return StatusCode::INTERNAL_SERVER_ERROR;
    }
    match kind {
        DeviceErrorKind::NotFound => StatusCode::NOT_FOUND,
        DeviceErrorKind::Offline | DeviceErrorKind::Busy => StatusCode::SERVICE_UNAVAILABLE,
        DeviceErrorKind::Unsupported | DeviceErrorKind::InvalidValue => {
            StatusCode::UNPROCESSABLE_ENTITY
        }
        DeviceErrorKind::Timeout => StatusCode::GATEWAY_TIMEOUT,
        DeviceErrorKind::Failed => StatusCode::BAD_GATEWAY,
    }
}

// The body of every error response (RFC 9457), for the API documentation;
// `problem_details` writes it.
#[derive(JsonSchema)]
#[expect(dead_code, reason = "only describes a body")]
struct Problem {
    // `about:blank` when the status says it all.
    r#type: Option<String>,
    title: Option<String>,
    status: Option<u16>,
    detail: Option<String>,
}

pub(crate) fn problem_response(ctx: &mut GenContext, status: Option<StatusCode>) -> ResponseDoc {
    let description = match status.map(|status| status.as_u16()) {
        None => "Any other error",
        Some(400) => "Malformed request",
        Some(401) => "Missing, unknown or disabled token",
        Some(403) => "Needs an admin token",
        Some(404) => "Not found",
        Some(409) => "The name or token is already in use",
        Some(422) => "Invalid request, or not something the device can do",
        Some(502) => "matterjs-server, the device or the database failed",
        Some(503) => "Not connected to matterjs-server, or the device is offline or busy",
        Some(504) => "The device or matterjs-server didn't answer in time",
        Some(_) => status
            .and_then(|status| status.canonical_reason())
            .unwrap_or("Error"),
    };
    let media = MediaType {
        schema: Some(SchemaObject {
            json_schema: ctx.schema.subschema_for::<Problem>(),
            example: None,
            external_docs: None,
        }),
        ..MediaType::default()
    };
    ResponseDoc {
        description: String::from(description),
        content: IndexMap::from([(String::from("application/problem+json"), media)]),
        ..ResponseDoc::default()
    }
}

// Error statuses routes document, by what the route does; `problems` takes
// several.
// A path id: malformed, or unknown.
pub(crate) const BY_ID: &[StatusCode] = &[StatusCode::BAD_REQUEST, StatusCode::NOT_FOUND];
// A JSON body: malformed, or invalid.
pub(crate) const BODY: &[StatusCode] = &[StatusCode::BAD_REQUEST, StatusCode::UNPROCESSABLE_ENTITY];
// A name or token another entry has.
pub(crate) const TAKEN: &[StatusCode] = &[StatusCode::CONFLICT];
// A request refused after parsing, e.g. one that would leave no admin.
pub(crate) const REFUSED: &[StatusCode] = &[StatusCode::UNPROCESSABLE_ENTITY];
// Commissioning: no device answered with the code.
pub(crate) const NOT_DISCOVERED: &[StatusCode] = &[StatusCode::NOT_FOUND];
// A call to matterjs-server or the device.
pub(crate) const MATTER: &[StatusCode] = &[
    StatusCode::BAD_GATEWAY,
    StatusCode::SERVICE_UNAVAILABLE,
    StatusCode::GATEWAY_TIMEOUT,
];
// The device hub has stopped.
pub(crate) const HUB_STOPPED: &[StatusCode] = &[StatusCode::SERVICE_UNAVAILABLE];

// Documents the errors an operation answers with, beyond the ones every
// operation (or its token) has.
pub(crate) fn problems<'a>(
    mut op: TransformOperation<'a>,
    groups: &[&[StatusCode]],
) -> TransformOperation<'a> {
    let responses = op.inner_mut().responses.get_or_insert_default();
    aide::generate::in_context(|ctx| {
        for &status in groups.iter().copied().flatten() {
            responses.responses.insert(
                aide::openapi::StatusCode::Code(status.as_u16()),
                ReferenceOr::Item(problem_response(ctx, Some(status))),
            );
        }
    });
    op
}

impl OperationOutput for ApiError {
    type Inner = Self;

    fn operation_response(ctx: &mut GenContext, _: &mut Operation) -> Option<ResponseDoc> {
        Some(problem_response(ctx, None))
    }

    // The `default` response.
    fn inferred_responses(
        ctx: &mut GenContext,
        operation: &mut Operation,
    ) -> Vec<(Option<u16>, ResponseDoc)> {
        Self::operation_response(ctx, operation)
            .map(|response| (None, response))
            .into_iter()
            .collect()
    }
}
