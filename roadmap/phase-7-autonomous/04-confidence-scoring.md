# 04 — Confidence Scoring

## What
Agent assesses its own output quality before committing.

## Where
- `src/agent.rs` — post-task self-evaluation

## How
1. After completing a task, agent reviews its own changes
2. Runs `cargo build`, `cargo test`, `cargo clippy`
3. Scores confidence: High (all pass), Medium (builds but warnings), Low (tests fail)
4. Low confidence → pause for human review instead of committing

## Effort
**M** (2-3 hours)

## Depends on
- 02 (git checkpointing for rollback if low confidence)
