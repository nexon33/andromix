# 07 — Watchdog (Stuck State Recovery)

## What
Detect and recover from stuck states: infinite loops, hung API calls, zombie processes.

## Where
- `src/agent.rs` — wrap task execution with timeout
- `src/main.rs` — supervisor loop

## How
1. Task timeout: 10 minutes max per task
2. API call timeout: 120 seconds (already partially in reqwest)
3. Tool timeout: 60 seconds per tool execution
4. On timeout: cancel task, rollback, move to next
5. Heartbeat logging to detect stuck states

## Effort
**M** (2-3 hours)

## Depends on
- 01, 02, 03 (task queue + checkpointing + rollback)
