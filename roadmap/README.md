# 🗺️ Andromix Roadmap

Granular task breakdown for each development phase.
Each task is a single file with acceptance criteria, the exact files to edit, and estimated effort.

## Phases

| # | Phase | Priority | Tasks | Status |
|---|-------|----------|-------|--------|
| 1 | [Reliability](phase-1-reliability/) | 🔴 P0/P1 | 8 | Not started |
| 2 | [Context Management](phase-2-context/) | 🟡 P1 | 5 | Not started |
| 3 | [Dual-Model Routing](phase-3-dual-model/) | 🟡 P1 | 5 | Not started |
| 4 | [Training Data Pipeline](phase-4-training-data/) | 🔵 P2 | 6 | Not started |
| 5 | [Mobile-Native](phase-5-mobile-native/) | 🔵 P2 | 7 | Not started |
| 6 | [Polyglot Migration](phase-6-polyglot-migration/) | ⚪ P3 | 10 | Not started |
| 7 | [Autonomous Operation](phase-7-autonomous/) | ⚪ P3 | 7 | Not started |
| 8 | [Distributed & Experimental](phase-8-distributed/) | ⚪ P4 | 6 | Not started |

## Task Format

Each `.md` file contains:
- **What**: One-sentence description
- **Why**: What breaks without it
- **Where**: Exact file(s) to edit
- **How**: Implementation sketch (5-20 lines of pseudocode/approach)
- **Acceptance**: How to verify it works
- **Effort**: S (< 1hr), M (1-4hr), L (4-8hr), XL (1-2 days)
- **Depends on**: Other tasks that must complete first

## Execution Order

Within each phase, tasks are numbered by dependency order.
Phases 1-2 are blocking. Phase 3+ can overlap.
