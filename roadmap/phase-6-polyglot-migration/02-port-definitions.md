# 02 — Port definitions.rs to definitions.poly

**Priority:** ⚪ P3

## What
Port tool schema definitions from Rust to Polyglot. Almost purely declarative JSON schemas.

## Where
- `crates/andromix-tools/src/definitions.rs` → `definitions.poly`

## Blockers
- [ ] Polyglot JSON literal support
- [ ] Polyglot string interpolation

## Effort
**M** (2-3 hours)

## Depends on
- 01 (types.poly proves the basic approach works)
