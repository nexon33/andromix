# 05 — Human-in-the-Loop Approval

## What
Pause and request human approval before destructive operations (file deletion, git force push, etc.).

## Where
- `crates/andromix-tools/src/executor.rs` — pre-execution check

## How
1. Classify tool calls by risk: safe (read, grep), moderate (write, edit), dangerous (rm, git push -f)
2. Dangerous operations → pause, show intent, wait for approval
3. Approval via notification tap or REPL input

## Effort
**M** (2-3 hours)

## Depends on
- Phase 5 task 07 (notifications for approval alerts)
