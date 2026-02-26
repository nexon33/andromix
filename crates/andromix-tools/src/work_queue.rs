use crate::registry::{Tool, ToolExecutionResult};
use andromix_memory::queue::{battery_level, is_charging, Priority, WorkQueue};
use async_trait::async_trait;
use serde_json::{json, Value};

/// Tool: persistent work queue with FTS5 mining and charge-aware scheduling.
pub struct WorkQueueTool;

impl WorkQueueTool {
    pub fn new() -> Self {
        Self
    }

    fn queue() -> anyhow::Result<WorkQueue> {
        WorkQueue::open_default()
    }
}

#[async_trait]
impl Tool for WorkQueueTool {
    fn name(&self) -> &str {
        "WorkQueue"
    }

    fn description(&self) -> &str {
        "Persistent SQLite work queue with FTS5 full-text mining. \
         Enqueue research/summarize/optimize tasks at any priority. \
         Background jobs (priority=background) only run when the phone is charging. \
         Mine completed job results with semantic keyword search.\n\
         Operations: enqueue, list, claim, complete, fail, cancel, stats, mine, battery."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "operation": {
                    "type": "string",
                    "enum": ["enqueue","list","claim","complete","fail","cancel","stats","mine","battery"],
                    "description": "Queue operation to perform"
                },
                "kind": {
                    "type": "string",
                    "description": "Job kind: research, summarize, optimize, embed, mine, etc. (enqueue)"
                },
                "payload": {
                    "type": "object",
                    "description": "Job payload — any JSON value (prompt, path, query…). (enqueue)"
                },
                "priority": {
                    "type": "string",
                    "enum": ["critical","high","medium","low","background"],
                    "description": "Job priority. 'background' only runs while charging. (enqueue, default: medium)"
                },
                "tags": {
                    "type": "string",
                    "description": "Comma-separated tags for filtering and mining. (enqueue)"
                },
                "max_retries": {
                    "type": "integer",
                    "description": "How many times to retry on failure. (enqueue, default: 3)"
                },
                "id": {
                    "type": "string",
                    "description": "Job ID for complete/fail/cancel operations"
                },
                "result": {
                    "type": "string",
                    "description": "Result text to store. (complete)"
                },
                "error": {
                    "type": "string",
                    "description": "Error message. (fail)"
                },
                "retry": {
                    "type": "boolean",
                    "description": "Whether to retry after failure. (fail, default: true)"
                },
                "status": {
                    "type": "string",
                    "description": "Filter by status for list. (list)"
                },
                "kind_filter": {
                    "type": "string",
                    "description": "Filter by job kind for list. (list)"
                },
                "limit": {
                    "type": "integer",
                    "description": "Max rows to return. (list/mine, default: 20)"
                },
                "query": {
                    "type": "string",
                    "description": "Full-text search query to mine completed results. (mine)"
                }
            },
            "required": ["operation"]
        })
    }

    async fn execute(&self, input: Value) -> ToolExecutionResult {
        let op = match input["operation"].as_str() {
            Some(o) => o,
            None => return ToolExecutionResult::error("operation is required"),
        };

        let q = match Self::queue() {
            Ok(q) => q,
            Err(e) => return ToolExecutionResult::error(format!("Failed to open queue: {e}")),
        };

        match op {
            // ── enqueue ─────────────────────────────────────────────────────
            "enqueue" => {
                let kind = input["kind"].as_str().unwrap_or("task").to_string();
                let payload = input.get("payload").cloned().unwrap_or(Value::Null);
                let priority = Priority::from_str(input["priority"].as_str().unwrap_or("medium"));
                let tags = input["tags"].as_str().unwrap_or("").to_string();
                let max_retries = input["max_retries"].as_u64().unwrap_or(3) as u32;

                match q.enqueue(kind, payload, priority, tags, max_retries) {
                    Ok(id) => ToolExecutionResult::text(format!(
                        "✅ Enqueued job [{id}] (priority: {}, charging-only: {})",
                        input["priority"].as_str().unwrap_or("medium"),
                        priority as u8 == 100,
                    )),
                    Err(e) => ToolExecutionResult::error(format!("Enqueue failed: {e}")),
                }
            }

            // ── list ─────────────────────────────────────────────────────────
            "list" => {
                let limit = input["limit"].as_u64().unwrap_or(20) as usize;
                let status = input["status"].as_str();
                let kind = input["kind_filter"].as_str();

                match q.list(status, kind, limit) {
                    Ok(items) if items.is_empty() => ToolExecutionResult::text("📋 Queue is empty"),
                    Ok(items) => {
                        let lines: Vec<String> = items.iter().map(|i| i.summary()).collect();
                        ToolExecutionResult::text(format!(
                            "📋 Queue ({} items):\n{}",
                            lines.len(),
                            lines.join("\n")
                        ))
                    }
                    Err(e) => ToolExecutionResult::error(format!("List failed: {e}")),
                }
            }

            // ── claim ────────────────────────────────────────────────────────
            "claim" => {
                let charging = is_charging();
                match q.claim_next(charging) {
                    Ok(Some(item)) => {
                        let j = serde_json::to_string_pretty(&item).unwrap_or_default();
                        ToolExecutionResult::text(format!(
                            "⚡ Claimed job (charging={charging}):\n{j}"
                        ))
                    }
                    Ok(None) => ToolExecutionResult::text(format!(
                        "💤 No pending jobs available (charging={charging})"
                    )),
                    Err(e) => ToolExecutionResult::error(format!("Claim failed: {e}")),
                }
            }

            // ── complete ──────────────────────────────────────────────────────
            "complete" => {
                let id = match input["id"].as_str() {
                    Some(id) => id,
                    None => return ToolExecutionResult::error("'id' required for complete"),
                };
                let result = input["result"].as_str().unwrap_or("{}");
                match q.complete(id, result) {
                    Ok(()) => ToolExecutionResult::text(format!("✅ Job [{id}] marked done")),
                    Err(e) => ToolExecutionResult::error(format!("Complete failed: {e}")),
                }
            }

            // ── fail ─────────────────────────────────────────────────────────
            "fail" => {
                let id = match input["id"].as_str() {
                    Some(id) => id,
                    None => return ToolExecutionResult::error("'id' required for fail"),
                };
                let error = input["error"].as_str().unwrap_or("unknown error");
                let retry = input["retry"].as_bool().unwrap_or(true);
                match q.fail(id, error, retry) {
                    Ok(()) => {
                        ToolExecutionResult::text(format!("❌ Job [{id}] failed (retry={retry})"))
                    }
                    Err(e) => ToolExecutionResult::error(format!("Fail update failed: {e}")),
                }
            }

            // ── cancel ────────────────────────────────────────────────────────
            "cancel" => {
                let id = match input["id"].as_str() {
                    Some(id) => id,
                    None => return ToolExecutionResult::error("'id' required for cancel"),
                };
                match q.cancel(id) {
                    Ok(()) => ToolExecutionResult::text(format!("🚫 Job [{id}] cancelled")),
                    Err(e) => ToolExecutionResult::error(format!("Cancel failed: {e}")),
                }
            }

            // ── stats ─────────────────────────────────────────────────────────
            "stats" => {
                let charging = is_charging();
                let level = battery_level()
                    .map(|l| format!("{}%", l))
                    .unwrap_or_else(|| "?".into());

                match q.stats() {
                    Ok(s) => ToolExecutionResult::text(format!(
                        "📊 Queue stats: {s}\n🔋 Battery: {level} | charging: {charging}"
                    )),
                    Err(e) => ToolExecutionResult::error(format!("Stats failed: {e}")),
                }
            }

            // ── mine ──────────────────────────────────────────────────────────
            "mine" => {
                let query = match input["query"].as_str() {
                    Some(q) => q,
                    None => return ToolExecutionResult::error("'query' required for mine"),
                };
                let limit = input["limit"].as_u64().unwrap_or(20) as usize;

                match q.mine(query, limit) {
                    Ok(results) if results.is_empty() => {
                        ToolExecutionResult::text(format!("🔍 No results for '{query}'"))
                    }
                    Ok(results) => {
                        let lines: Vec<String> = results
                            .iter()
                            .map(|r| {
                                format!(
                                    "[{}] {} | {} | {}\n    {}",
                                    &r.id[..8],
                                    r.kind,
                                    r.tags,
                                    r.snippet,
                                    r.result
                                        .as_deref()
                                        .unwrap_or("")
                                        .chars()
                                        .take(200)
                                        .collect::<String>()
                                )
                            })
                            .collect();
                        ToolExecutionResult::text(format!(
                            "🔍 Mine results for '{query}' ({} hits):\n\n{}",
                            lines.len(),
                            lines.join("\n\n")
                        ))
                    }
                    Err(e) => ToolExecutionResult::error(format!("Mine failed: {e}")),
                }
            }

            // ── battery ───────────────────────────────────────────────────────
            "battery" => {
                let charging = is_charging();
                let level = battery_level()
                    .map(|l| format!("{}%", l))
                    .unwrap_or_else(|| "unknown".into());
                ToolExecutionResult::text(format!(
                    "🔋 Battery: {level} | Charging: {charging}\n\
                     Background jobs will {run} while plugged in.",
                    run = if charging {
                        "run NOW"
                    } else {
                        "wait until charged"
                    }
                ))
            }

            _ => ToolExecutionResult::error(format!("Unknown operation: {op}")),
        }
    }
}

impl Default for WorkQueueTool {
    fn default() -> Self {
        Self::new()
    }
}
