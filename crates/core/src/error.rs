//! Error type shared by all crates.

use crate::types::PageIndex;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("document not found: {0}")]
    NotFound(String),
    #[error("invalid page index {0}")]
    InvalidPage(PageIndex),
    #[error("document is password protected")]
    PasswordProtected,
    #[error("PDF engine unavailable: {0}")]
    EngineUnavailable(String),
    #[error("io error: {0}")]
    Io(String),
    #[error("parse error: {0}")]
    Parse(String),
}

pub type CoreResult<T> = Result<T, CoreError>;
