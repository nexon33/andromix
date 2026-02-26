# 07 — Notification Integration

**Priority:** 🔵 P2

## What
Send Android notifications when tasks complete or need input, using `termux-notification`.

## Why
Agent runs in background → user needs to know when to check back.

## Where
- `src/agent.rs` — after task completion
- `src/repl.rs` — when agent needs input

## How
1. `termux-notification --title "Andromix" --content "Task complete: fixed input.rs" --id andromix`
2. On task complete: notify with summary
3. On error: notify with error type
4. On input needed: notify with vibrate
5. Clear notification on user return

## Acceptance
- [ ] Notification appears on task completion
- [ ] Notification appears on error
- [ ] Notification includes useful summary
- [ ] Tapping notification focuses Termux

## Effort
**S** (1 hour)

## Depends on
Nothing
