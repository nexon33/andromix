# 01 — Full Request/Response Pair Logging

**Priority:** 🔵 P2

## What
Log complete API request/response pairs with token counts in structured JSONL.

## Why
Fine-tuning requires exact input/output pairs. Current logging misses some fields.

## Where
- `src/agent.rs` — before/after API calls
- `crates/andromix-session/` — logging infrastructure

## How
1. Before each API call, serialize the full request body to JSONL
2. After response, log the full response with usage stats
3. Pair them with a shared `turn_id`
4. Include: messages sent, model, temperature, max_tokens, response content, token counts

## Acceptance
- [ ] Every API call has a paired request + response in JSONL
- [ ] Token counts (input, output, cache) are logged
- [ ] Turn IDs link requests to responses
- [ ] Log files are valid JSONL (one JSON object per line)

## Effort
**M** (2-3 hours)

## Depends on
Nothing
