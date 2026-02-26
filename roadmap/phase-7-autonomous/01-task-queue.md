# 01 — Task Queue

**Priority:** ⚪ P3

## What
Submit tasks to a persistent queue. Agent works through them sequentially or in priority order.

## Where
- `src/agent.rs` — task processing loop
- New: `tasks.json` persistent queue file

## How
1. `andromix task add "Fix the input handler UTF-8 bug"`
2. Tasks stored in `tasks.json` with priority, status, created_at
3. `andromix task list` shows queue
4. Agent picks next task, works on it, marks complete/failed
5. Failed tasks get retry count and error log

## Acceptance
- [ ] Tasks persist across restarts
- [ ] Agent processes tasks in priority order
- [ ] Failed tasks logged with error
- [ ] `/tasks` shows current queue in REPL

## Effort
**M** (2-3 hours)

## Depends on
- Phase 1 (reliability must be solid before autonomous operation)
