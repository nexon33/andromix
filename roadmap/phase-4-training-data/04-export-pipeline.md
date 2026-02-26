# 04 — Export Pipeline (JSONL → Training Format)

**Priority:** 🔵 P2

## What
CLI command to export session logs into fine-tuning-ready format (Anthropic or OpenAI format).

## Why
Raw JSONL needs filtering, cleaning, and reformatting before it's useful for training.

## Where
- `src/main.rs` — add `export` subcommand
- New module in andromix-session for export logic

## How
1. `andromix export --format anthropic --sessions ./sessions/ --output training.jsonl`
2. Filter: skip failed sessions, sessions < 3 turns, sessions with conversation corruption
3. Clean: remove tool execution details, keep only user/assistant message pairs
4. Format: convert to target format (Anthropic Messages API format or OpenAI chat format)

## Acceptance
- [ ] Export command produces valid training JSONL
- [ ] Filtering removes low-quality sessions
- [ ] Output format matches target API spec
- [ ] Can export to both Anthropic and OpenAI formats

## Effort
**L** (4-6 hours)

## Depends on
- 01, 02, 03 (needs good logging data to export)
