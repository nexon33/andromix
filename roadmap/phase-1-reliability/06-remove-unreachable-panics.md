# 06 — Replace unreachable!() with Error Handling

**Priority:** 🟡 P1

## What
Replace all `unreachable!()` calls in client.rs and elsewhere with proper error variants that return gracefully.

## Why
`unreachable!()` crashes the process on unexpected API response shapes. Should log and return an error.

## Where
- `crates/andromix-api/src/client.rs` — line ~259 and others
- Grep for `unreachable!()` across entire workspace

## How
1. `grep -rn 'unreachable!' --include='*.rs'` to find all instances
2. For each one, determine the context and add an appropriate error variant
3. Replace with `return Err(anyhow!("Unexpected response shape: {:?}", data))` or similar

## Acceptance
- [ ] Zero `unreachable!()` calls in the codebase (except truly unreachable match arms on exhaustive enums)
- [ ] Unexpected API responses produce error logs, not crashes
- [ ] `cargo build --release` clean

## Effort
**S** (30 min - 1 hour)

## Depends on
Nothing — standalone fix
