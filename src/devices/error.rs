use schemars::JsonSchema;
use serde::Serialize;

use crate::matter::error::MatterError;
use crate::matter::protocol::{CommissionFailureReason, ErrorCode, Status};
use crate::models::action::ActionKind;
use crate::models::device::DeviceId;

#[derive(Debug, thiserror::Error)]
pub enum DeviceError {
    #[error("device {0} not found")]
    NotFound(DeviceId),
    #[error("preset {0} not found")]
    PresetNotFound(i32),
    #[error("device {0} is offline")]
    Offline(DeviceId),
    // Its bridge reports it unreachable.
    #[error("device {0} can't be reached through its bridge")]
    Unreachable(DeviceId),
    #[error("the device doesn't support {0:?}")]
    Unsupported(ActionKind),
    #[error("invalid value: {0}")]
    InvalidValue(String),
    #[error("device {0} has no state a preset can restore")]
    NotRestorable(DeviceId),
    #[error("the device hub has stopped")]
    Unavailable,
    #[error(transparent)]
    Matter(#[from] MatterError),
}

/// What went wrong with a device, for responses that report several devices'
/// outcomes at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceErrorKind {
    NotFound,
    /// Unreachable, not ready, or matterjs-server is disconnected.
    Offline,
    Unsupported,
    InvalidValue,
    Busy,
    /// No answer in time.
    Timeout,
    Failed,
}

impl DeviceError {
    #[must_use]
    pub fn kind(&self) -> DeviceErrorKind {
        match self {
            Self::NotFound(_) | Self::PresetNotFound(_) => DeviceErrorKind::NotFound,
            Self::Offline(_) | Self::Unreachable(_) => DeviceErrorKind::Offline,
            Self::Unsupported(_) | Self::NotRestorable(_) => DeviceErrorKind::Unsupported,
            Self::InvalidValue(_) => DeviceErrorKind::InvalidValue,
            Self::Unavailable => DeviceErrorKind::Failed,
            Self::Matter(e) => DeviceErrorKind::from(e),
        }
    }
}

// The one classification of Matter failures; HTTP statuses derive from it.
// A status the device sent comes first, then the commissioning failure
// reason, then the server's error code.
impl From<&MatterError> for DeviceErrorKind {
    fn from(e: &MatterError) -> Self {
        match e {
            MatterError::Disconnected => Self::Offline,
            MatterError::Timeout => Self::Timeout,
            MatterError::Status { status, .. } => Self::by_status(*status).unwrap_or(Self::Failed),
            MatterError::Server {
                code,
                status,
                reason,
                ..
            } => status
                .and_then(Self::by_status)
                .unwrap_or_else(|| reason.map_or_else(|| Self::by_code(*code), Self::by_reason)),
            MatterError::Protocol(_) => Self::Failed,
        }
    }
}

impl DeviceErrorKind {
    fn by_status(status: Status) -> Option<Self> {
        match status {
            Status::UnsupportedCommand
            | Status::UnsupportedCluster
            | Status::UnsupportedEndpoint => Some(Self::Unsupported),
            Status::ConstraintError => Some(Self::InvalidValue),
            Status::Busy => Some(Self::Busy),
            Status::Timeout => Some(Self::Timeout),
            _ => None,
        }
    }

    fn by_reason(reason: CommissionFailureReason) -> Self {
        match reason {
            // No device answered with this code.
            CommissionFailureReason::NotDiscovered => Self::NotFound,
            // A wrong or malformed code, or a device that isn't certified.
            CommissionFailureReason::PasscodeMismatch
            | CommissionFailureReason::InvalidPayload
            | CommissionFailureReason::AttestationRejected => Self::InvalidValue,
            CommissionFailureReason::Timeout => Self::Timeout,
            CommissionFailureReason::Other => Self::Failed,
        }
    }

    fn by_code(code: ErrorCode) -> Self {
        match code {
            ErrorCode::NodeNotReady | ErrorCode::NodeNotResolving => Self::Offline,
            ErrorCode::NodeNotExists => Self::NotFound,
            _ => Self::Failed,
        }
    }
}
