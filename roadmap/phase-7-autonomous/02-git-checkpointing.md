# 02 — Git Checkpointing

**Priority:** ⚪ P3

## What
Auto-commit before and after each task for rollback capability.

## Where
- `src/agent.rs` — before/after task execution

## How
1. Before task: `git stash` or `git commit -m "checkpoint: before <task>"`
2. After task: `git commit -m "andromix: <task summary>"`
3. On failure: `git reset --hard <checkpoint>`
4. Tag checkpoints for easy navigation

## Acceptance
- [ ] Each task creates before/after git commits
- [ ] Failed tasks are automatically rolled back
- [ ] Checkpoint commits are identifiable (prefix/tag)
- [ ] No data loss on rollback

## Effort
**M** (2-3 hours)

## Depends on
- 01 (task queue defines task boundaries)
