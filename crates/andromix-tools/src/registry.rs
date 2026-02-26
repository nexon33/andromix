use crate::redaction::RedactionMiddleware;
use andromix_core::types::{ToolDefinition, ToolResultContent};
use async_trait::async_trait;
use serde_json::Value;
use std::collections::HashMap;

/// Every tool implements this trait.
#[async_trait]
pub trait Tool: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn input_schema(&self) -> Value;
    async fn execute(&self, input: Value) -> ToolExecutionResult;

    /// Returns true if the tool execution needs human approval (e.g. destructive actions).
    fn requires_approval(&self, _input: &Value) -> bool {
        false
    }
}

#[derive(Clone)]
pub struct ToolExecutionResult {
    pub content: Vec<ToolResultContent>,
    pub is_error: bool,
}

impl ToolExecutionResult {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content: vec![ToolResultContent::text(text)],
            is_error: false,
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            content: vec![ToolResultContent::text(message)],
            is_error: true,
        }
    }

    /// Return an image (with optional text description) as the result
    pub fn image(
        media_type: impl Into<String>,
        base64_data: impl Into<String>,
        description: Option<String>,
    ) -> Self {
        let mut content = Vec::new();
        if let Some(desc) = description {
            content.push(ToolResultContent::text(desc));
        }
        content.push(ToolResultContent::image(media_type, base64_data));
        Self {
            content,
            is_error: false,
        }
    }

    pub fn success_with_content(
        text: impl Into<String>,
        additional_content: Option<Vec<ToolResultContent>>,
    ) -> Self {
        let mut content = vec![ToolResultContent::text(text)];
        if let Some(mut additional) = additional_content {
            content.append(&mut additional);
        }
        Self {
            content,
            is_error: false,
        }
    }
}

pub struct ToolRegistry {
    tools: HashMap<String, Box<dyn Tool>>,
    redaction_middleware: Option<RedactionMiddleware>,
    approval_callback: Option<Box<dyn Fn(&str, &Value) -> bool + Send + Sync>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self {
            tools: HashMap::new(),
            redaction_middleware: None,
            approval_callback: None,
        }
    }

    pub fn with_approval(
        mut self,
        callback: Box<dyn Fn(&str, &Value) -> bool + Send + Sync>,
    ) -> Self {
        self.approval_callback = Some(callback);
        self
    }

    pub fn with_redaction(mut self) -> Self {
        self.redaction_middleware = Some(RedactionMiddleware::default());
        self
    }

    pub fn register(&mut self, tool: Box<dyn Tool>) {
        self.tools.insert(tool.name().to_string(), tool);
    }

    pub fn definitions(&self) -> Vec<ToolDefinition> {
        self.tools
            .values()
            .map(|t| ToolDefinition {
                name: t.name().to_string(),
                description: t.description().to_string(),
                input_schema: t.input_schema(),
            })
            .collect()
    }

    pub async fn execute(&self, name: &str, input: Value) -> ToolExecutionResult {
        match self.tools.get(name) {
            Some(tool) => {
                // Check if approval is needed
                if tool.requires_approval(&input) {
                    if let Some(ref callback) = self.approval_callback {
                        if !callback(name, &input) {
                            return ToolExecutionResult::error("Tool execution denied by user.");
                        }
                    }
                }

                let mut result = tool.execute(input.clone()).await;

                // Apply redaction middleware if enabled
                if let Some(middleware) = &self.redaction_middleware {
                    result = self.apply_redaction(middleware, name, &input, result);
                }

                result
            }
            None => ToolExecutionResult::error(format!("Unknown tool: {name}")),
        }
    }

    /// Apply redaction middleware to tool results
    fn apply_redaction(
        &self,
        middleware: &RedactionMiddleware,
        tool_name: &str,
        input: &Value,
        mut result: ToolExecutionResult,
    ) -> ToolExecutionResult {
        // Extract file path from input if available
        let file_path = input
            .get("file_path")
            .or_else(|| input.get("path"))
            .and_then(|v| v.as_str());

        // Apply redaction to each content item
        for content_item in &mut result.content {
            if let Some(text) = &mut content_item.text {
                let redaction_result = middleware.filter_content(text, tool_name, file_path);

                if let Some(block_reason) = redaction_result.blocked {
                    return ToolExecutionResult::error(format!("Access blocked: {}", block_reason));
                }

                if redaction_result.redacted {
                    *text = redaction_result.content;

                    // Add redaction notice if content was modified
                    if !redaction_result.applied_rules.is_empty() {
                        let mut notices = Vec::new();
                        for rule in &redaction_result.applied_rules {
                            notices.push(format!(
                                "{} ({:?}): {} matches",
                                rule.rule_description, rule.severity, rule.matches
                            ));
                        }

                        let notice =
                            format!("\n\n<!-- REDACTION APPLIED: {} -->", notices.join(", "));
                        text.push_str(&notice);
                    }
                }
            }
        }

        result
    }

    pub fn default_registry() -> Self {
        let mut registry = Self::new();
        registry.register(Box::new(crate::bash::BashTool::new()));
        registry.register(Box::new(crate::read::ReadTool));
        registry.register(Box::new(crate::write::WriteTool));
        registry.register(Box::new(crate::edit::EditTool));
        registry.register(Box::new(crate::glob_tool::GlobTool));
        registry.register(Box::new(crate::grep_tool::GrepTool));
        registry.register(Box::new(crate::git::GitTool));
        registry.register(Box::new(crate::tree::TreeTool::new()));
        registry.register(Box::new(crate::code_quality::CodeQualityTool::new()));
        registry.register(Box::new(
            crate::session_control::SessionControlWrapper::new(),
        ));

        registry.register(Box::new(crate::multi_clipboard::MultiClipboardTool::new()));
        registry.register(Box::new(crate::work_queue::WorkQueueTool::new()));
        registry.register(Box::new(crate::screenshot::ScreenshotTool::new()));
        registry.register(Box::new(crate::camera::CameraTool::new()));
        registry.register(Box::new(crate::speak::SpeakTool::new()));
        registry.register(Box::new(crate::internet::WebSearchTool::new()));
        registry.register(Box::new(crate::internet::WebFetchTool));
        registry
    }

    /// Create registry with redaction enabled by default
    pub fn secure_registry() -> Self {
        Self::default_registry().with_redaction()
    }

    /// Get redaction statistics if middleware is enabled
    pub fn redaction_stats(&self) -> Option<String> {
        self.redaction_middleware.as_ref().map(|middleware| {
            let stats = middleware.get_stats();
            format!(
                "Redaction Stats: {} policies ({} enabled), {} rules active",
                stats.total_policies, stats.enabled_policies, stats.total_rules
            )
        })
    }
}
