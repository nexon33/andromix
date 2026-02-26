# 01 — Voice Input (Speech-to-Text)

**Priority:** 🔵 P2

## What
Record audio via `termux-microphone-record`, send to Gemini for transcription, feed result to agent as a user message.

## Why
Hands-free interaction. Talk to the agent while looking at code on screen.

## Where
- `crates/andromix-tools/src/` — new voice tool
- `src/repl.rs` — voice input trigger (e.g., `/voice` or hotkey)

## How
1. `/voice` starts recording: `termux-microphone-record -f /tmp/voice.m4a -l 10`
2. Press Enter or wait for silence to stop
3. Send audio to Gemini's speech-to-text API
4. Insert transcribed text as user message
5. Process normally through the agent

## Acceptance
- [ ] `/voice` records and transcribes
- [ ] Transcription accuracy is usable for coding commands
- [ ] Timeout after 30s of recording
- [ ] Clear feedback during recording ("🎙️ Recording...")

## Effort
**M** (2-3 hours)

## Depends on
- Phase 3 task 01 (Google OAuth for Gemini)
