# 02 — Gemini API Client

**Priority:** 🟡 P1

## What
Add a Gemini API client that can send messages and stream responses, matching the interface of the Anthropic client.

## Why
Need a second model for routing. Gemini is faster and cheaper for exploration tasks.

## Where
- `crates/andromix-api/src/gemini.rs` (new file)
- `crates/andromix-api/src/lib.rs` — export new module

## How
1. Implement `GeminiClient` with `send_message()` and `stream_message()`
2. Map Andromix message format to Gemini's API format (contents, parts, roles)
3. Handle Gemini's SSE streaming format (different from Anthropic's)
4. Map Gemini's response back to Andromix's `Content` types

## Acceptance
- [ ] Can send a simple message to Gemini and get a response
- [ ] Streaming works with word-boundary buffering
- [ ] Tool calls from Gemini are parsed into Andromix tool_use format
- [ ] Error responses are handled gracefully

## Effort
**L** (4-6 hours)

## Depends on
- 01 (Google OAuth for authentication)
