use andromix_core::types::StopReason;

/// Events emitted during streaming
#[derive(Debug, Clone)]
pub enum StreamEvent {
    /// Assistant is producing text
    TextDelta(String),
    /// Prefill phase has started
    PrefillStart,
    /// Progress update during prefill
    PrefillProgress { current: usize, total: usize },
    /// Assistant is calling a tool
    ToolUseStart { id: String, name: String },
    /// Partial JSON input for the tool
    ToolInputDelta(String),
    /// Tool use block is complete, input is fully assembled
    ToolUseComplete {
        id: String,
        name: String,
        input: serde_json::Value,
    },
    /// Message complete with stop reason
    MessageComplete { stop_reason: StopReason },
    /// Usage statistics
    Usage {
        input_tokens: u64,
        output_tokens: u64,
    },
    /// An error occurred
    Error(String),
    /// Exported KV Cache for modular prefix caching
    CacheExport(serde_json::Value),
}
