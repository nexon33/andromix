# 04 — Parallel Model Calls

**Priority:** 🔵 P2

## What
For independent sub-tasks, call both models in parallel and merge results.

## Why
Some operations benefit from parallelism (e.g., read 3 files with Gemini while Claude plans the fix).

## Where
- `src/agent.rs` — tool execution orchestration

## How
1. When agent identifies independent sub-tasks, spawn them on different models
2. Use `tokio::join!` for parallel execution
3. Merge results into the conversation

## Acceptance
- [ ] Independent tool calls can be routed to different models
- [ ] Results merge correctly into conversation history
- [ ] Failure of one model doesn't block the other

## Effort
**L** (4-6 hours)

## Depends on
- 02, 03 (both clients working + routing)
