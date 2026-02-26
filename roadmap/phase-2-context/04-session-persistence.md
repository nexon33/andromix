# 04 — Session Persistence (Save/Load Conversation)

**Priority:** 🟡 P1

## What
Save full conversation state to disk so sessions can be resumed after process restart.

## Why
Termux process can be killed by Android at any time. Losing a 30-minute debugging session is painful.

## Where
- `crates/andromix-session/src/` — persistence logic
- `src/agent.rs` — save after each turn, load on startup

## How
1. After each completed turn (user + assistant + tools), serialize conversation to `sessions/<id>/state.json`
2. On startup with `--resume <id>`, deserialize and continue
3. State includes: messages, token counts, model config, timestamp

```rust
#[derive(Serialize, Deserialize)]
struct SessionState {
    id: String,
    messages: Vec<Message>,
    model: String,
    created_at: String,
    last_turn_at: String,
}
```

## Acceptance
- [ ] Session auto-saves after each turn
- [ ] `andromix --resume <session-id>` restores conversation
- [ ] Resumed session can continue normally with API
- [ ] Graceful handling of corrupted/missing state files

## Effort
**M** (2-3 hours)

## Depends on
- 02 (token counts should be included in saved state)
