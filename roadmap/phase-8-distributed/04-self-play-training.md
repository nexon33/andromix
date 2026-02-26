# 04 — Self-Play Training

**Priority:** ⚪ P4

## What
Agent generates tasks for itself, attempts them, evaluates results. Fully autonomous training data generation.

## How
1. Agent generates coding tasks from codebase analysis
2. Attempts each task with git checkpointing
3. Self-evaluates: does it compile? Do tests pass? Is the code clean?
4. Logs successful task completions as training examples
5. Logs failures as negative examples

## Effort
**XL** (1-2 weeks)

## Depends on
- Phase 7 (autonomous operation + confidence scoring)
- Phase 4 (training data pipeline)
