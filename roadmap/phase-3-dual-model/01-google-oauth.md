# 01 — Google OAuth Token Management

**Priority:** 🟡 P1

## What
Wire up Google OAuth for Gemini API access with automatic token refresh.

## Why
Gemini is needed for cheap/fast exploration tasks. OAuth tokens expire and need refresh.

## Where
- `crates/andromix-core/src/auth.rs` — existing OAuth scaffold
- `crates/andromix-api/src/client.rs` — add Gemini client

## How
1. Load OAuth credentials from `~/.config/andromix/google_oauth.json`
2. Implement token refresh flow using refresh_token
3. Cache access token in memory, refresh when expired
4. Add `GeminiClient` struct alongside existing `AnthropicClient`

## Acceptance
- [ ] Google OAuth tokens load and refresh automatically
- [ ] Gemini API calls succeed with valid token
- [ ] Expired tokens are refreshed transparently
- [ ] Missing credentials produce clear error, not crash

## Effort
**M** (2-3 hours)

## Depends on
Nothing
