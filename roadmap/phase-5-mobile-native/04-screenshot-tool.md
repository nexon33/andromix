# 04 — Screenshot Tool

**Priority:** 🔵 P2

## What
Capture terminal/screen state and send to vision model for self-correction.

## Why
Agent can see what the user sees. Self-correct rendering issues. Verify TUI output.

## Where
- `crates/andromix-tools/src/` — add Screenshot tool
- `crates/andromix-tools/src/registry.rs` — register

## How
1. Use `screencap -p /tmp/screenshot.png` (requires root or scoped storage)
2. Fallback: capture terminal buffer as text (no root needed)
3. Base64 encode and send to vision model
4. Return analysis

## Acceptance
- [ ] Screenshot tool captures current screen
- [ ] Fallback to text buffer capture if screencap unavailable
- [ ] Vision model receives and analyzes the image
- [ ] Works without root (text fallback)

## Effort
**M** (2-3 hours)

## Depends on
Nothing
