# 03 — Task Classifier for Model Routing

**Priority:** 🟡 P1

## What
Classify incoming tasks to route them to the appropriate model (Claude for reasoning, Gemini for exploration).

## Why
Claude Opus is expensive and slow but accurate. Gemini is fast and cheap but less precise. Use each where it excels.

## Where
- `src/agent.rs` — before API call, route based on task type

## How
1. Simple heuristic classifier (no ML needed):
   - File read/tree/grep requests → Gemini
   - Code generation, complex edits, reasoning → Claude
   - Error analysis, debugging → Claude
   - Simple questions → Gemini
2. Classify based on user message content + current agent state
3. Allow user override: `/claude` forces Claude, `/gemini` forces Gemini

```rust
enum ModelRoute {
    Claude,
    Gemini,
    Auto,
}

fn classify_task(message: &str, context: &AgentState) -> ModelRoute {
    if message.starts_with("/claude") { return ModelRoute::Claude; }
    if message.starts_with("/gemini") { return ModelRoute::Gemini; }
    // Heuristic: if message mentions "read", "find", "search", "list" → Gemini
    // If message mentions "fix", "implement", "refactor", "debug" → Claude
    // Default: Claude (safer)
}
```

## Acceptance
- [ ] Auto-routing selects appropriate model based on task type
- [ ] `/claude` and `/gemini` overrides work
- [ ] Model used is displayed in response header
- [ ] Fallback to other model on failure

## Effort
**M** (2-3 hours)

## Depends on
- 02 (Gemini client must be working)
