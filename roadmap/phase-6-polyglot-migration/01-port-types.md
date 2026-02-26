# 01 — Port types.rs to types.poly

**Priority:** ⚪ P3

## What
Port `andromix-core/types.rs` from Rust to Polyglot syntax as the first migration candidate.

## Why
Pure data types with minimal logic. Perfect first test of Polyglot's type system.

## Where
- `crates/andromix-core/src/types.rs` → `crates/andromix-core/src/types.poly`
- Polyglot compiler must handle: structs, enums, derive macros, serde

## How
1. Identify all types in types.rs
2. Write equivalent Polyglot declarations
3. Compile through Polyglot → Rust → binary
4. Verify identical behavior with existing tests

## Blockers
- [ ] Polyglot enum support with associated data
- [ ] Polyglot serde/derive integration
- [ ] Polyglot module import system

## Acceptance
- [ ] types.poly compiles to equivalent Rust
- [ ] All existing tests pass against Polyglot-generated types
- [ ] No functional regression

## Effort
**L** (4-8 hours)

## Depends on
Polyglot compiler supporting enums and structs
