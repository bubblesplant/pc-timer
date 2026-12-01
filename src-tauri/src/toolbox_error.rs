use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct CommandError {
    pub code: &'static str,
    pub message: String,
    pub retryable: bool,
}

impl CommandError {
    pub(crate) fn new(code: &'static str, message: impl Into<String>, retryable: bool) -> Self {
        Self {
            code,
            message: message.into(),
            retryable,
        }
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::new("INVALID_ARGUMENT", message, false)
    }

    pub(crate) fn unavailable(message: impl Into<String>) -> Self {
        Self::new("NOT_AVAILABLE", message, false)
    }

    pub(crate) fn busy(message: impl Into<String>) -> Self {
        Self::new("BUSY", message, true)
    }

    pub(crate) fn stale(message: impl Into<String>) -> Self {
        Self::new("STALE_REVISION", message, true)
    }

    pub(crate) fn denied(message: impl Into<String>) -> Self {
        Self::new("PERMISSION_DENIED", message, false)
    }

    pub(crate) fn limit(message: impl Into<String>) -> Self {
        Self::new("LIMIT_EXCEEDED", message, false)
    }

    pub(crate) fn io(message: impl Into<String>) -> Self {
        Self::new("IO_FAILED", message, true)
    }

    pub(crate) fn cancelled(message: impl Into<String>) -> Self {
        Self::new("CANCELLED", message, false)
    }
}
