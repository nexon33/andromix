# 03 — Camera Tool

**Priority:** 🔵 P2

## What
Agent can take photos using phone camera and analyze them with vision models.

## Why
Photograph whiteboards, error messages on other screens, physical documents.

## Where
- `crates/andromix-tools/src/` — add Camera tool definition and executor
- `crates/andromix-tools/src/registry.rs` — register tool

## How
1. Define `take_photo` tool: `{ camera_id: 0|1, description: "..." }`
2. Execute: `termux-camera-photo -c <id> /tmp/photo.jpg`
3. Read photo, base64 encode, send to vision model as image content
4. Return model's description of the image

## Acceptance
- [ ] Agent can request photos via tool_use
- [ ] Front and back cameras supported
- [ ] Image sent to vision model for analysis
- [ ] Photo saved in session directory for logging

## Effort
**M** (2-3 hours)

## Depends on
Nothing (termux-camera-photo is standalone)
