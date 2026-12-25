use thiserror::Error;

/// Domain errors produced by Makey core operations.
#[derive(Debug, Error)]
pub enum MakeyError {
    #[error("SCOPE_VIOLATION: path '{path}' escapes project root '{root}'")]
    ScopeViolation { path: String, root: String },

    #[error("REVISION_CONFLICT: expected revision {expected}, actual revision {actual}")]
    RevisionConflict { expected: u64, actual: u64 },

    #[error("NOTHING_TO_UNDO: no prior manifest snapshots found in .makey/history")]
    NothingToUndo,

    #[error("INVALID_INPUT: {0}")]
    InvalidInput(String),

    #[error("PARSE_ERROR: {0}")]
    ParseError(String),

    #[error("NOT_FOUND: {0}")]
    NotFound(String),

    #[error("IO_ERROR: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON_ERROR: {0}")]
    Json(#[from] serde_json::Error),
}

impl MakeyError {
    /// Returns a machine-readable error code for JSON and MCP responses.
    pub fn code(&self) -> &'static str {
        match self {
            Self::ScopeViolation { .. } => "SCOPE_VIOLATION",
            Self::RevisionConflict { .. } => "REVISION_CONFLICT",
            Self::NothingToUndo => "NOTHING_TO_UNDO",
            Self::InvalidInput(_) => "INVALID_INPUT",
            Self::ParseError(_) => "PARSE_ERROR",
            Self::NotFound(_) => "NOT_FOUND",
            Self::Io(_) => "IO_ERROR",
            Self::Json(_) => "JSON_ERROR",
        }
    }
}

pub type MakeyResult<T> = Result<T, MakeyError>;
