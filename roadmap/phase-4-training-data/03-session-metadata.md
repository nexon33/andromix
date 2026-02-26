# 03 — Session Metadata

**Priority:** 🔵 P2

## What
Record session-level metadata: git state, working directory, files modified, total cost, duration.

## Why
Context for training data. Need to know what the agent was working on and whether it succeeded.

## Where
- `crates/andromix-session/` — session management
- `src/agent.rs` — collect metadata during session

## How
1. On session start: record git branch, HEAD commit, working directory, dirty files
2. During session: track files modified by tools, commands run
3. On session end: total duration, total cost, final git state, exit reason
4. Write to `sessions/<id>/metadata.json`

## Acceptance
- [ ] metadata.json created for every session
- [ ] Git state captured at start and end
- [ ] Files modified by tools are tracked
- [ ] Duration and cost included

## Effort
**M** (2-3 hours)

## Depends on
Nothing
