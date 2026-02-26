# 07 — Terminal State Guard (Raw Mode Cleanup)

**Priority:** 🟡 P1

## What
Ensure terminal raw mode is disabled on ALL exit paths — panic, error return, Ctrl+C, tool failure, anything.

## Why
When the process crashes or exits abnormally, the terminal stays in raw mode, making bash unusable until `reset`.

## Where
- `crates/andromix-tui/src/app.rs` — terminal setup, `run()`
- `src/main.rs` — entry point

## How
1. Add a `TerminalGuard` struct that calls `disable_raw_mode()` + `execute!(stdout(), LeaveAlternateScreen)` in its `Drop` impl
2. Create it at the start of `run()` so it's cleaned up on any exit
3. Add a `std::panic::set_hook` that also restores terminal state

```rust
struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = crossterm::terminal::disable_raw_mode();
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::terminal::LeaveAlternateScreen
        );
    }
}

// In main or run():
let _guard = TerminalGuard;
std::panic::set_hook(Box::new(|info| {
    let _ = crossterm::terminal::disable_raw_mode();
    let _ = crossterm::execute!(std::io::stdout(), crossterm::terminal::LeaveAlternateScreen);
    eprintln!("Panic: {}", info);
}));
```

## Acceptance
- [ ] `panic!("test")` in any code path leaves terminal in usable state
- [ ] Ctrl+C leaves terminal in usable state
- [ ] Error returns leave terminal in usable state
- [ ] No more need for `reset` after crashes

## Effort
**S** (30 min)

## Depends on
Nothing — standalone fix
