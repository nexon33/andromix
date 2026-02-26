# 06 — Background Execution

## What
Agent continues working when Termux is backgrounded or phone is locked.

## Where
- `src/main.rs` — process management
- Termux wake-lock integration

## How
1. `termux-wake-lock` to prevent CPU sleep
2. Run agent loop in background with `nohup` or as termux service
3. Log output to file when no terminal
4. Resume TUI display when user returns

## Effort
**M** (2-3 hours)

## Depends on
- 01 (task queue — needs tasks to work on in background)
