use crate::matter::protocol::{CommissionFailureReason, ErrorCode, ErrorResponse, Status};

#[derive(Debug, thiserror::Error)]
pub enum MatterError {
    #[error("not connected to matterjs-server")]
    Disconnected,
    #[error("matterjs-server did not respond in time")]
    Timeout,
    #[error(
        "matterjs-server error {code:?} (status {status:?}, cluster status {cluster_status:?}, reason {reason:?}): {}",
        details.as_deref().unwrap_or("no details")
    )]
    Server {
        code: ErrorCode,
        details: Option<String>,
        status: Option<Status>,
        cluster_status: Option<u8>,
        reason: Option<CommissionFailureReason>,
    },
    // The request succeeded but the device refused it, e.g. a
    // `write_attribute` result with a non-success status.
    #[error("device answered with status {status:?} (cluster status {cluster_status:?})")]
    Status {
        status: Status,
        cluster_status: Option<u8>,
    },
    #[error("unexpected data from matterjs-server: {0}")]
    Protocol(#[from] serde_json::Error),
}

impl From<ErrorResponse> for MatterError {
    fn from(response: ErrorResponse) -> Self {
        Self::Server {
            code: response.error_code,
            details: response.details,
            status: response.status,
            cluster_status: response.cluster_status,
            reason: response.reason,
        }
    }
}
