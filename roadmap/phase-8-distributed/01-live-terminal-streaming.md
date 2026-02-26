# 01 — Live Terminal Streaming (WebSocket)

**Priority:** ⚪ P4

## What
WebSocket server that streams terminal output to a browser-based observer view.

## Where
- New module in `crates/andromix-tui/` for WebSocket server
- Simple HTML/JS client

## How
1. Embed a lightweight WebSocket server (tokio-tungstenite)
2. Broadcast terminal buffer updates to connected clients
3. Browser client renders terminal output (xterm.js)
4. Read-only view — observer cannot send input

## Effort
**L** (4-6 hours)

## Depends on
Nothing (standalone feature)
