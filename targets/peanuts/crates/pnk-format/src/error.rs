//! Error type for `.pnk` reading, writing, and verification.

use std::fmt;

/// Why a `.pnk` archive or sub-document was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PnkError {
    pub code: String,
    pub message: String,
}

impl PnkError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> PnkError {
        PnkError { code: code.into(), message: message.into() }
    }
}

impl fmt::Display for PnkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for PnkError {}
