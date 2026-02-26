use thiserror::Error;

#[derive(Error, Debug)]
pub enum AndromixError {
    #[error("API error: {status} - {message}")]
    Api { status: u16, message: String },

    #[error("API rate limited, retry after {retry_after_ms}ms")]
    RateLimited { retry_after_ms: u64 },

    #[error("API overloaded")]
    Overloaded,

    #[error("Stream error: {0}")]
    Stream(String),

    #[error("Tool execution failed: {tool_name} - {message}")]
    ToolExecution { tool_name: String, message: String },

    #[error("Configuration error: {0}")]
    Config(String),

    #[error("Permission denied: {path}")]
    PermissionDenied { path: String },

    #[error("File not found: {path}")]
    FileNotFound { path: String },

    #[error(transparent)]
    Io(#[from] std::io::Error),

    #[error(transparent)]
    Json(#[from] serde_json::Error),

    #[error(transparent)]
    Http(#[from] reqwest::Error),

    #[error("Database error: {0}")]
    Database(#[from] rusqlite::Error),

    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

pub type Result<T> = std::result::Result<T, AndromixError>;
