# 03 — Port executor.rs to executor.poly

## What
Port tool execution logic from Rust to Polyglot.

## Where
- `crates/andromix-tools/src/executor.rs` → `executor.poly`

## Blockers
- [ ] Polyglot async/await
- [ ] Polyglot error handling (Result type)
- [ ] Polyglot process spawning (Command equivalent)

## Effort
**L** (4-6 hours)

## Depends on
- 01, 02
