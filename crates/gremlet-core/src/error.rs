//! The error every operation returns, with the stable codes of the public API (API-5).

use std::fmt;

/// A stable, machine-readable error code. The REST API maps each to an HTTP status
/// and returns it as the `code` member of an RFC 9457 problem document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorCode {
    InvalidInput,
    Unauthenticated,
    Forbidden,
    /// Only a signed-in session may call this, and the request came with a token.
    SessionRequired,
    NotFound,
    Conflict,
    RateLimited,
    /// Another change ran into this one at the same moment and nothing was done; the same
    /// request again succeeds.
    TryAgain,
    /// The change reached a service outside the platform (GitHub, for one) before it failed,
    /// so that service may already have taken it; check before sending it again.
    OutcomeUnknown,
    Internal,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidInput => "invalid_input",
            Self::Unauthenticated => "unauthenticated",
            Self::Forbidden => "forbidden",
            Self::SessionRequired => "session_required",
            Self::NotFound => "not_found",
            Self::Conflict => "conflict",
            Self::RateLimited => "rate_limited",
            Self::TryAgain => "try_again",
            Self::OutcomeUnknown => "outcome_unknown",
            Self::Internal => "internal",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code}: {message}")]
pub struct Error {
    pub code: ErrorCode,
    pub message: String,
    /// For `rate_limited` and `try_again`: whole seconds until a retry can succeed.
    pub retry_after: Option<u64>,
    /// An internal failure that a new transaction can get past: a deadlock or a serialization
    /// failure in the database.
    transient: bool,
    /// Whether the cause of an internal failure is already in the log.
    logged: bool,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retry_after: None,
            transient: false,
            logged: false,
        }
    }

    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidInput, message)
    }

    pub fn unauthenticated(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Unauthenticated, message)
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Forbidden, message)
    }

    pub fn session_required(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::SessionRequired, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotFound, message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Conflict, message)
    }

    pub fn rate_limited(message: impl Into<String>, retry_after: u64) -> Self {
        Self {
            retry_after: Some(retry_after),
            ..Self::new(ErrorCode::RateLimited, message)
        }
    }

    /// An internal failure. The message is for the log; callers show a generic text.
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message)
    }

    /// An internal failure that a new transaction can get past, such as a deadlock.
    pub fn transient(message: impl Into<String>) -> Self {
        Self {
            transient: true,
            ..Self::internal(message)
        }
    }

    /// Nothing was done because another change ran at the same moment; the caller may send
    /// the same request again after `retry_after` seconds.
    pub fn try_again(message: impl Into<String>) -> Self {
        Self {
            retry_after: Some(1),
            ..Self::new(ErrorCode::TryAgain, message)
        }
    }

    /// The change failed after it reached a service outside the platform, which may already
    /// have taken it.
    pub fn outcome_unknown(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::OutcomeUnknown, message)
    }

    /// Whether a new transaction can get past this failure.
    pub fn is_transient(&self) -> bool {
        self.transient
    }

    /// The same error, noted as already logged where it was made.
    pub fn logged(self) -> Self {
        Self {
            logged: true,
            ..self
        }
    }

    /// Whether the cause is already in the log.
    pub fn is_logged(&self) -> bool {
        self.logged
    }
}
