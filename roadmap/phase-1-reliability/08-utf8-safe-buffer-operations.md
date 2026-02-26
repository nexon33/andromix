# 08 — UTF-8 Safe Buffer Operations

**Priority:** 🟡 P1

## What
Fix all byte vs char indexing mismatches in the input handler to prevent panics on non-ASCII input.

## Why
`input.rs:205 assertion failed: self.is_char_boundary(idx)` — slicing a String at a byte offset that was calculated as a char offset. Any emoji or non-Latin text crashes the input handler.

## Where
- `crates/andromix-tui/src/input.rs` — all buffer manipulation methods

## How
1. Audit every `self.buffer[..pos]` and `self.buffer[pos..]` usage
2. Replace byte-indexed slicing with char-aware operations:

```rust
// BAD: cursor_pos is char count but used as byte index
let (before, after) = self.buffer.split_at(self.cursor_pos);

// GOOD: convert char position to byte position
fn char_to_byte_pos(s: &str, char_pos: usize) -> usize {
    s.char_indices()
        .nth(char_pos)
        .map(|(i, _)| i)
        .unwrap_or(s.len())
}
let byte_pos = char_to_byte_pos(&self.buffer, self.cursor_pos);
let (before, after) = self.buffer.split_at(byte_pos);
```

3. Add `cursor_byte_pos` field that's maintained alongside `cursor_pos` for O(1) lookups
4. Update insert, delete, cursor movement, and selection methods

## Acceptance
- [ ] Typing emoji (🎉, 🦀, 中文) doesn't panic
- [ ] Cursor movement through multi-byte chars works correctly
- [ ] Delete/backspace on multi-byte chars removes the whole char
- [ ] Paste of multi-byte text inserts correctly
- [ ] `cargo test` passes (add a test with emoji input)

## Effort
**M** (2-3 hours) — many call sites to audit

## Depends on
Nothing — standalone fix
