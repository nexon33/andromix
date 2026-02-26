# 03 — Multi-Device Coordination

**Priority:** ⚪ P4

## What
Multiple phones running Andromix agents coordinate via mesh networking.

## How
1. Use poly-node's QUIC + ed25519 for device discovery and communication
2. Task distribution: split work across devices
3. Result aggregation: merge outputs
4. Uses gridmesh for mesh networking layer

## Effort
**XL** (1-2 weeks)

## Depends on
- Phase 7 (autonomous operation must work on single device first)
