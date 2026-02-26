# 05 — Polyglot Compiler Integration

**Priority:** ⚪ P4

## What
Andromix becomes the IDE for the Polyglot language — edit, compile, test `.poly` files as a first-class workflow.

## How
1. Wire poly-lsp into Andromix for code intelligence
2. `polyglot build` as a native tool alongside cargo build
3. Polyglot error messages parsed and displayed in TUI
4. Agent understands `.poly` syntax natively (tree-sitter grammar in andromix-polyglot)

## Effort
**XL** (1-2 weeks)

## Depends on
- Phase 6 (Polyglot migration proves the language works)
