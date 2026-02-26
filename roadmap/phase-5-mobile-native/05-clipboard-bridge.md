# 05 — Clipboard Bridge

**Priority:** 🔵 P2

## What
Bridge between Andromix and Android system clipboard using `termux-clipboard-get/set`.

## Why
Copy code from browser, paste into agent. Copy agent output to other apps.

## Where
- `crates/andromix-tools/src/` — clipboard tool
- Input handler — detect system paste

## How
1. `termux-clipboard-get` → read Android clipboard
2. `termux-clipboard-set` → write to Android clipboard
3. Agent can use clipboard as a tool
4. User can `/paste` to inject clipboard content as message

## Acceptance
- [ ] `/paste` inserts clipboard content into input
- [ ] Agent can read/write clipboard via tools
- [ ] Cross-app copy/paste works (browser → andromix → editor)

## Effort
**S** (1 hour)

## Depends on
Nothing
