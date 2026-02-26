# Task 08: Snapdragon 8 Elite Acceleration & Keyed Inference

## Objective
Target the ASUS ROG Phone 10 (Snapdragon 8 Elite Gen 5) for 50+ tokens/second local inference using Nanbeige 4.1-3B, while ensuring the model weights are cryptographically "locked" to the hardware.

## Key Technical Requirements

### 1. Keyed Weight Transformation (Model IP Protection)
- **Protocol**: Secret Permutation of weights.
- **Implementation**: 
    - At ingestion, the model weights $W$ are permuted by a secret key $K$: $W_{keyed} = P(W, K)$.
    - The key $K$ is stored in the Qualcomm SPU (Secure Processing Unit).
    - At runtime, the input tensor $X$ is permuted by $K$ before the first layer.
- **Benefit**: Weights are functionally useless noise on-disk and in-RAM to any process outside the SPU-verified inference worker.

### 2. Adreno 8-series GPU (Vulkan/Candle)
- Implement a `Vulkan` backend for the `candle` inference engine.
- Optimize for the Adreno GPU's **Sliced Architecture** and 18MB HPM cache.
- Target: 20-30 tokens/second for 16-bit quants.

### 3. Hexagon NPU (LiteRT / QNN)
- Implement FFI bindings to the Qualcomm Neural Network (QNN) SDK.
- Target: 50+ tokens/second for INT4/INT2 quantized models.
- Power Profile: Sub-2W execution for sustained multi-agent swarm operations.

## Success Criteria
- [ ] 100% hardware-backed weight protection (verified by attempting a raw RAM dump).
- [ ] Sustained 45+ tok/s on Nanbeige 4.1-3B.
- [ ] Successful integration with Andromix TEE manager.
