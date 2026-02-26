# 05 — Cost Tracking Per Model

**Priority:** 🔵 P2

## What
Track API costs per model per session and display running totals.

## Why
Need visibility into how much each model costs to optimize routing decisions.

## Where
- `src/agent.rs` — after each API response
- `crates/andromix-core/src/types.rs` — cost tracking types

## How
1. Parse `usage` from API responses (input_tokens, output_tokens, cache hits)
2. Apply pricing: Claude Opus input $15/M, output $75/M; Gemini Pro input $1.25/M, output $5/M
3. Accumulate per-session totals by model
4. Display with `/cost` command
5. Log to session metadata

## Acceptance
- [ ] Running cost tracked per model
- [ ] `/cost` shows session cost breakdown
- [ ] Cost logged in session metadata
- [ ] Pricing is configurable (model prices change)

## Effort
**S** (1-2 hours)

## Depends on
- 02 (need both model clients to track both)
