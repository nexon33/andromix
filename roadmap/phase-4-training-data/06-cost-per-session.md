# 06 — Cost Per Session Tracking

**Priority:** 🔵 P2

## What
Track and display total API cost per session.

## Why
Need to know ROI per session. Expensive failed sessions = waste.

## Where
- `src/agent.rs` — accumulate costs from API usage
- Session metadata

## How
1. After each API response, calculate cost from usage stats
2. Accumulate running total per session
3. Display on session exit: "Session cost: $0.47 (Claude: $0.42, Gemini: $0.05)"
4. Store in metadata.json

## Acceptance
- [ ] Cost displayed on session exit
- [ ] Stored in session metadata
- [ ] Breakdown by model
- [ ] Configurable pricing rates

## Effort
**S** (1 hour)

## Depends on
- Phase 3 task 05 (cost tracking per model)
