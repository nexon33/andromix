# 02 — Tool Execution Traces

**Priority:** 🔵 P2

## What
Log detailed tool execution traces: tool name, args, start time, duration, result size, success/failure.

## Why
Understanding tool performance and failure patterns is critical for improving the agent.

## Where
- `crates/andromix-tools/src/executor.rs` — wrap tool execution with timing
- Session logging infrastructure

## How
1. Record `Instant::now()` before each tool call
2. After completion, log: `{ tool, args, duration_ms, result_bytes, success, error? }`
3. Write to `sessions/<id>/tool_traces.jsonl`

## Acceptance
- [ ] Every tool execution has a trace entry
- [ ] Duration is accurate to millisecond
- [ ] Failed tools include error message
- [ ] Traces are queryable for performance analysis

## Effort
**S** (1-2 hours)

## Depends on
Nothing
