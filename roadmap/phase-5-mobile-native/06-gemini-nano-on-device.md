# 06 — Gemini Nano On-Device Inference

**Priority:** ⚪ P3

## What
Use Android's AICore / Gemini Nano for on-device inference — intent classification, embeddings, fast local responses.

## Why
Zero-latency classification. No network needed. NPU-accelerated. Free.

## Where
- `crates/andromix-core/` — local inference module
- Termux bridge to AICore (if accessible)

## How
1. Investigate AICore accessibility from Termux (may need Android app bridge)
2. If accessible: implement intent classification (route voice commands locally)
3. If not: use ONNX Runtime with a small model as fallback
4. Use for: task classification, embedding generation, voice intent

## Acceptance
- [ ] Local inference produces results without network
- [ ] Intent classification works for common commands
- [ ] Latency < 100ms for classification
- [ ] Fallback to API if local model unavailable

## Effort
**XL** (1-2 days) — research + implementation

## Depends on
- 01 (voice input is the primary use case)
