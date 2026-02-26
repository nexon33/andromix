# 05 — Session Quality Annotation

**Priority:** 🔵 P2

## What
CLI tool to review sessions and mark them as good/bad training examples.

## Why
Not all sessions are equal. Need human judgment to label training quality.

## Where
- `src/main.rs` — add `review` subcommand
- Session metadata updates

## How
1. `andromix review` — interactive TUI showing session summaries
2. For each session: show turns, tools used, outcome
3. User marks: ✅ good, ❌ bad, ⚠️ partial
4. Annotation stored in `metadata.json`
5. Export pipeline respects annotations (only export ✅ sessions)

## Acceptance
- [ ] Review command shows session summaries
- [ ] Can annotate sessions with quality labels
- [ ] Annotations persist in metadata
- [ ] Export pipeline filters by annotation

## Effort
**M** (2-3 hours)

## Depends on
- 03 (session metadata)
