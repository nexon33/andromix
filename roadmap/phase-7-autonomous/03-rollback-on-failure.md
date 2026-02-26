# 03 — Rollback on Failure

## What
Automatically revert to last known good state when a task fails.

## Where
- `src/agent.rs` — task completion handler

## How
1. After task failure, check if build still passes
2. If build broken: `git reset --hard` to checkpoint
3. If build passes but task failed: keep changes, log failure
4. Alert user via notification

## Effort
**S** (1 hour)

## Depends on
- 02
