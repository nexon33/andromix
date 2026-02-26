# 02 — Voice Output (TTS)

**Priority:** 🔵 P2

## What
Speak agent responses using `termux-tts-speak`.

## Why
Audio feedback while phone is in pocket or screen is off.

## Where
- `src/repl.rs` — after rendering agent response
- Config toggle for TTS mode

## How
1. After agent response is complete, extract plain text (strip markdown/code)
2. Call `termux-tts-speak "response text"`
3. Toggle with `/tts on|off`
4. Only speak summaries, not code blocks

## Acceptance
- [ ] Agent responses are spoken aloud when TTS is on
- [ ] Code blocks are skipped (not spoken)
- [ ] `/tts off` silences immediately
- [ ] Works with bluetooth headphones

## Effort
**S** (1-2 hours)

## Depends on
Nothing (termux-tts-speak is standalone)
