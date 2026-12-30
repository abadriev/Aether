use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::ProviderId;

#[derive(Debug, Clone, PartialEq, Eq, Error, Serialize, Deserialize)]
pub enum CoreError {
    #[error("resource not found")]
    NotFound,
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error("database error: {0}")]
    Db(String),
    #[error("i/o error: {0}")]
    Io(String),
    #[error("audio error: {0}")]
    Audio(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("authentication required for provider {provider:?}")]
    Auth { provider: ProviderId },
    #[error("rate limited; retry after {retry_after_ms} ms")]
    RateLimited { retry_after_ms: u64 },
    #[error("operation cancelled")]
    Cancelled,
    #[error("unsupported: {0}")]
    Unsupported(String),
}
