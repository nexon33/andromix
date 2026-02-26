use super::k_quants::{
    BlockQ2K, BlockQ3K, BlockQ4K, BlockQ4_0, BlockQ5K, BlockQ6K, BlockQ8K, BlockQ8_0, QK8_0, QK_K,
    GgmlType,
};
use crate::Result;

#[allow(unused_imports)]
#[cfg(target_arch = "aarch64")]
use core::arch::aarch64::*;

/// SDOT: acc[i] += dot(a[i*4..i*4+4], b[i*4..i*4+4]) for i in 0..4
/// Single instruction on dotprod, 5-instruction fallback otherwise.
#[inline(always)]
unsafe fn vdot_s32(mut acc: int32x4_t, a: int8x16_t, b: int8x16_t) -> int32x4_t {
    #[cfg(target_feature = "dotprod")]
    {
        core::arch::asm!(
            "sdot {0:v}.4s, {1:v}.16b, {2:v}.16b",
            inout(vreg) acc,
            in(vreg) a,
            in(vreg) b,
            options(pure, nomem, nostack),
        );
        acc
    }
    #[cfg(not(target_feature = "dotprod"))]
    {
        let lo = vmull_s8(vget_low_s8(a), vget_low_s8(b));
        let hi = vmull_s8(vget_high_s8(a), vget_high_s8(b));
        vaddq_s32(acc, vaddq_s32(vpaddlq_s16(lo), vpaddlq_s16(hi)))
    }
}

/// NEON-optimized quantization of f32 -> Q8_0.
/// Replaces the scalar from_float in the matmul hot path.
#[inline(always)]
pub(crate) fn quantize_row_q8_0(xs: &[f32], ys: &mut [BlockQ8_0]) -> Result<()> {
    let k = xs.len();
    if !k.is_multiple_of(QK8_0) {
        crate::bail!("quantize_row_q8_0: {k} is not divisible by {QK8_0}");
    }
    let nb = k / QK8_0;
    if ys.len() != nb {
        crate::bail!("size mismatch {} {} {}", xs.len(), ys.len(), QK8_0);
    }

    unsafe {
        for i in 0..nb {
            let src = xs.as_ptr().add(i * QK8_0);

            // Load 32 floats as 8 x float32x4_t
            let v0 = vld1q_f32(src);
            let v1 = vld1q_f32(src.add(4));
            let v2 = vld1q_f32(src.add(8));
            let v3 = vld1q_f32(src.add(12));
            let v4 = vld1q_f32(src.add(16));
            let v5 = vld1q_f32(src.add(20));
            let v6 = vld1q_f32(src.add(24));
            let v7 = vld1q_f32(src.add(28));

            // Find absolute max across all 32 values using NEON
            let a0 = vmaxq_f32(vabsq_f32(v0), vabsq_f32(v1));
            let a1 = vmaxq_f32(vabsq_f32(v2), vabsq_f32(v3));
            let a2 = vmaxq_f32(vabsq_f32(v4), vabsq_f32(v5));
            let a3 = vmaxq_f32(vabsq_f32(v6), vabsq_f32(v7));
            let a01 = vmaxq_f32(a0, a1);
            let a23 = vmaxq_f32(a2, a3);
            let amax_v = vmaxq_f32(a01, a23);
            let amax = vmaxvq_f32(amax_v);

            let d = amax / 127.0f32;
            let id = if d != 0.0f32 { 1.0f32 / d } else { 0.0f32 };
            ys[i].d = half::f16::from_f32(d);

            // Quantize: round(x * id) as i8, using NEON vcvtnq_s32_f32 (round-to-nearest)
            let id_v = vdupq_n_f32(id);

            let q0 = vcvtnq_s32_f32(vmulq_f32(v0, id_v));
            let q1 = vcvtnq_s32_f32(vmulq_f32(v1, id_v));
            let q2 = vcvtnq_s32_f32(vmulq_f32(v2, id_v));
            let q3 = vcvtnq_s32_f32(vmulq_f32(v3, id_v));
            let q4 = vcvtnq_s32_f32(vmulq_f32(v4, id_v));
            let q5 = vcvtnq_s32_f32(vmulq_f32(v5, id_v));
            let q6 = vcvtnq_s32_f32(vmulq_f32(v6, id_v));
            let q7 = vcvtnq_s32_f32(vmulq_f32(v7, id_v));

            // Narrow i32 -> i16 -> i8
            let s01 = vcombine_s16(vqmovn_s32(q0), vqmovn_s32(q1));
            let s23 = vcombine_s16(vqmovn_s32(q2), vqmovn_s32(q3));
            let s45 = vcombine_s16(vqmovn_s32(q4), vqmovn_s32(q5));
            let s67 = vcombine_s16(vqmovn_s32(q6), vqmovn_s32(q7));

            let b0 = vcombine_s8(vqmovn_s16(s01), vqmovn_s16(s23));
            let b1 = vcombine_s8(vqmovn_s16(s45), vqmovn_s16(s67));

            // Store 32 int8 values
            vst1q_s8(ys[i].qs.as_mut_ptr(), b0);
            vst1q_s8(ys[i].qs.as_mut_ptr().add(16), b1);
        }
    }
    Ok(())
}

// ── Q8K NEON quantization (256 floats → Q8K block) ──────────────────────────

/// NEON-optimized quantization of f32 -> Q8K (256-element blocks).
/// Hot path for Q6K matmul: every output projection matmul quantizes the RHS to Q8K.
#[inline(always)]
pub(crate) fn quantize_row_q8k(xs: &[f32], ys: &mut [BlockQ8K]) -> Result<()> {
    let k = xs.len();
    if !k.is_multiple_of(QK_K) {
        crate::bail!("quantize_row_q8k: {k} is not divisible by {QK_K}");
    }
    let nb = k / QK_K;
    if ys.len() != nb {
        crate::bail!("size mismatch {} {} {}", xs.len(), ys.len(), QK_K);
    }

    unsafe {
        for i in 0..nb {
            let src = xs.as_ptr().add(i * QK_K);

            // Find absolute max across 256 values using NEON
            // Process 8 floats at a time × 32 iterations = 256 floats
            let mut amax = vdupq_n_f32(0.0f32);
            for j in (0..QK_K).step_by(8) {
                let v0 = vld1q_f32(src.add(j));
                let v1 = vld1q_f32(src.add(j + 4));
                amax = vmaxq_f32(amax, vmaxq_f32(vabsq_f32(v0), vabsq_f32(v1)));
            }
            let max_val = vmaxvq_f32(amax);

            if max_val == 0.0f32 {
                ys[i].d = 0.0f32;
                ys[i].qs.fill(0);
                ys[i].bsums.fill(0);
                continue;
            }

            // Scale factor: map max to 127
            let iscale = 127.0f32 / max_val;
            ys[i].d = 1.0f32 / iscale;

            let id_v = vdupq_n_f32(iscale);

            // Quantize 256 floats → i8 and compute bsums (sum of each 16-element group)
            for j in 0..16 {
                let base = j * 16;
                // Load 16 floats as 4 × float32x4_t
                let v0 = vld1q_f32(src.add(base));
                let v1 = vld1q_f32(src.add(base + 4));
                let v2 = vld1q_f32(src.add(base + 8));
                let v3 = vld1q_f32(src.add(base + 12));

                // Round to nearest int: vcvtnq_s32_f32
                let q0 = vcvtnq_s32_f32(vmulq_f32(v0, id_v));
                let q1 = vcvtnq_s32_f32(vmulq_f32(v1, id_v));
                let q2 = vcvtnq_s32_f32(vmulq_f32(v2, id_v));
                let q3 = vcvtnq_s32_f32(vmulq_f32(v3, id_v));

                // Narrow i32 → i16 → i8 (saturating)
                let s01 = vcombine_s16(vqmovn_s32(q0), vqmovn_s32(q1));
                let s23 = vcombine_s16(vqmovn_s32(q2), vqmovn_s32(q3));
                let b = vcombine_s8(vqmovn_s16(s01), vqmovn_s16(s23));

                // Store 16 int8 values
                vst1q_s8(ys[i].qs.as_mut_ptr().add(base), b);

                // Compute bsum: sum of 16 int8 values → i16
                // Sum the i32 accumulators (which hold the pre-saturation values)
                let sum = vaddvq_s32(q0) + vaddvq_s32(q1) + vaddvq_s32(q2) + vaddvq_s32(q3);
                ys[i].bsums[j] = sum as i16;
            }
        }
    }
    Ok(())
}

// ── Q4_0 × Q8_0 dot product ──────────────────────────────────────────────────

/// Inline helper for ARM prefetch (L1 data cache, read, no temporal hint)
#[inline(always)]
unsafe fn prefetch_l1(ptr: *const u8) {
    core::arch::asm!("prfm pldl1keep, [{ptr}]", ptr = in(reg) ptr, options(nomem, nostack));
}

#[inline(always)]
pub(crate) fn vec_dot_q4_0_q8_0(n: usize, xs: &[BlockQ4_0], ys: &[BlockQ8_0]) -> Result<f32> {
    let qk = QK8_0;
    let nb = n / qk;
    if !n.is_multiple_of(QK8_0) {
        crate::bail!("vec_dot_q4_0_q8_0: {n} is not divisible by {qk}")
    }

    unsafe {
        let mut sumv0 = vdupq_n_f32(0.0f32);
        let mut sumv1 = vdupq_n_f32(0.0f32);
        let mut sumv2 = vdupq_n_f32(0.0f32);
        let mut sumv3 = vdupq_n_f32(0.0f32);
        let mask_lo = vdupq_n_u8(0x0f);
        let s8b = vdupq_n_s8(8);

        // Process 4 blocks per iteration for maximum ILP on Oryon cores
        let nb4 = nb / 4;
        for i in 0..nb4 {
            let base = 4 * i;

            // Prefetch next iteration's data (4 blocks ahead = 4*18 + 4*34 = 208 bytes)
            if i + 1 < nb4 {
                let next = base + 4;
                prefetch_l1(xs.as_ptr().add(next) as *const u8);
                prefetch_l1(xs.as_ptr().add(next + 2) as *const u8);
                prefetch_l1(ys.as_ptr().add(next) as *const u8);
                prefetch_l1(ys.as_ptr().add(next + 2) as *const u8);
            }

            let x0 = &xs[base];
            let x1 = &xs[base + 1];
            let x2 = &xs[base + 2];
            let x3 = &xs[base + 3];
            let y0 = &ys[base];
            let y1 = &ys[base + 1];
            let y2 = &ys[base + 2];
            let y3 = &ys[base + 3];

            // Extract nibbles for all 4 blocks
            let v0 = vld1q_u8(x0.qs.as_ptr());
            let v0l = vsubq_s8(vreinterpretq_s8_u8(vandq_u8(v0, mask_lo)), s8b);
            let v0h = vsubq_s8(vreinterpretq_s8_u8(vshrq_n_u8(v0, 4)), s8b);

            let v1 = vld1q_u8(x1.qs.as_ptr());
            let v1l = vsubq_s8(vreinterpretq_s8_u8(vandq_u8(v1, mask_lo)), s8b);
            let v1h = vsubq_s8(vreinterpretq_s8_u8(vshrq_n_u8(v1, 4)), s8b);

            let v2 = vld1q_u8(x2.qs.as_ptr());
            let v2l = vsubq_s8(vreinterpretq_s8_u8(vandq_u8(v2, mask_lo)), s8b);
            let v2h = vsubq_s8(vreinterpretq_s8_u8(vshrq_n_u8(v2, 4)), s8b);

            let v3 = vld1q_u8(x3.qs.as_ptr());
            let v3l = vsubq_s8(vreinterpretq_s8_u8(vandq_u8(v3, mask_lo)), s8b);
            let v3h = vsubq_s8(vreinterpretq_s8_u8(vshrq_n_u8(v3, 4)), s8b);

            // Load Q8 values
            let y0l = vld1q_s8(y0.qs.as_ptr());
            let y0h = vld1q_s8(y0.qs.as_ptr().add(16));
            let y1l = vld1q_s8(y1.qs.as_ptr());
            let y1h = vld1q_s8(y1.qs.as_ptr().add(16));
            let y2l = vld1q_s8(y2.qs.as_ptr());
            let y2h = vld1q_s8(y2.qs.as_ptr().add(16));
            let y3l = vld1q_s8(y3.qs.as_ptr());
            let y3h = vld1q_s8(y3.qs.as_ptr().add(16));

            // SDOT — 4 independent accumulations for maximum ILP
            let zero = vdupq_n_s32(0);
            let s0 = vdot_s32(vdot_s32(zero, v0l, y0l), v0h, y0h);
            let s1 = vdot_s32(vdot_s32(zero, v1l, y1l), v1h, y1h);
            let s2 = vdot_s32(vdot_s32(zero, v2l, y2l), v2h, y2h);
            let s3 = vdot_s32(vdot_s32(zero, v3l, y3l), v3h, y3h);

            sumv0 = vmlaq_n_f32(sumv0, vcvtq_f32_s32(s0), x0.d.to_f32() * y0.d.to_f32());
            sumv1 = vmlaq_n_f32(sumv1, vcvtq_f32_s32(s1), x1.d.to_f32() * y1.d.to_f32());
            sumv2 = vmlaq_n_f32(sumv2, vcvtq_f32_s32(s2), x2.d.to_f32() * y2.d.to_f32());
            sumv3 = vmlaq_n_f32(sumv3, vcvtq_f32_s32(s3), x3.d.to_f32() * y3.d.to_f32());
        }

        let mut tail = vaddvq_f32(vaddq_f32(vaddq_f32(sumv0, sumv1), vaddq_f32(sumv2, sumv3)));

        // Handle remaining 0-3 blocks
        for i in nb4 * 4..nb {
            let x0 = &xs[i];
            let y0 = &ys[i];
            let v0 = vld1q_u8(x0.qs.as_ptr());
            let v0l = vsubq_s8(vreinterpretq_s8_u8(vandq_u8(v0, mask_lo)), s8b);
            let v0h = vsubq_s8(vreinterpretq_s8_u8(vshrq_n_u8(v0, 4)), s8b);
            let y0l = vld1q_s8(y0.qs.as_ptr());
            let y0h = vld1q_s8(y0.qs.as_ptr().add(16));
            let zero = vdupq_n_s32(0);
            let s0 = vdot_s32(vdot_s32(zero, v0l, y0l), v0h, y0h);
            tail += vaddvq_s32(s0) as f32 * x0.d.to_f32() * y0.d.to_f32();
        }

        Ok(tail)
    }
}

// ── Q8_0 × Q8_0 dot product ──────────────────────────────────────────────────

#[inline(always)]
pub(crate) fn vec_dot_q8_0_q8_0(n: usize, xs: &[BlockQ8_0], ys: &[BlockQ8_0]) -> Result<f32> {
    let qk = QK8_0;
    if !n.is_multiple_of(qk) {
        crate::bail!("vec_dot_q8_0_q8_0: {n} is not divisible by {qk}")
    }
    let nb = n / qk;
    unsafe {
        let mut sumf = 0.0f32;
        for i in 0..nb {
            let x0 = &xs[i];
            let y0 = &ys[i];

            let x0_0 = vld1q_s8(x0.qs.as_ptr());
            let x0_1 = vld1q_s8(x0.qs.as_ptr().add(16));
            let y0_0 = vld1q_s8(y0.qs.as_ptr());
            let y0_1 = vld1q_s8(y0.qs.as_ptr().add(16));

            let zero = vdupq_n_s32(0);
            let sum_i = vdot_s32(vdot_s32(zero, x0_0, y0_0), x0_1, y0_1);

            sumf += vaddvq_s32(sum_i) as f32 * x0.d.to_f32() * y0.d.to_f32();
        }
        Ok(sumf)
    }
}

// ── Q8K × Q8K dot product ─────────────────────────────────────────────────────

#[inline(always)]
pub(crate) fn vec_dot_q8k_q8k(n: usize, xs: &[BlockQ8K], ys: &[BlockQ8K]) -> Result<f32> {
    let qk = QK_K;
    if !n.is_multiple_of(qk) {
        crate::bail!("vec_dot_q8k_q8k: {n} is not divisible by {qk}")
    }
    unsafe {
        let mut sumf = 0.0f32;
        for (xs, ys) in xs.iter().zip(ys.iter()) {
            let mut sum_i = vdupq_n_s32(0);
            let scale = xs.d * ys.d;
            let xs_ptr = xs.qs.as_ptr();
            let ys_ptr = ys.qs.as_ptr();
            for i in (0..QK_K).step_by(16) {
                let xs_v = vld1q_s8(xs_ptr.add(i));
                let ys_v = vld1q_s8(ys_ptr.add(i));
                sum_i = vdot_s32(sum_i, xs_v, ys_v);
            }
            sumf += vaddvq_s32(sum_i) as f32 * scale
        }
        Ok(sumf)
    }
}

// ── K-quant fallbacks ─────────────────────────────────────────────────────────

#[inline(always)]
pub(crate) fn vec_dot_q4k_q8k(n: usize, xs: &[BlockQ4K], ys: &[BlockQ8K]) -> Result<f32> {
    BlockQ4K::vec_dot_unopt(n, xs, ys)
}

/// NEON-optimized Q6_K × Q8_K dot product.
/// Each Q6K block = 256 values encoded as 6-bit integers with per-16 scales.
/// Layout: ql[128] (lower 4 bits), qh[64] (upper 2 bits), scales[16], d (f16).
#[inline(always)]
pub(crate) fn vec_dot_q6k_q8k(n: usize, xs: &[BlockQ6K], ys: &[BlockQ8K]) -> Result<f32> {
    if !n.is_multiple_of(QK_K) {
        crate::bail!("vec_dot_q6k_q8k: {n} is not divisible by {QK_K}")
    }

    unsafe {
        let mut sum = 0.0f32;

        for (x, y) in xs.iter().zip(ys.iter()) {
            let d = x.d.to_f32() * y.d;
            let ql = x.ql.as_ptr();
            let qh = x.qh.as_ptr();
            let q8 = y.qs.as_ptr();
            let sc = x.scales.as_ptr();

            let mask4 = vdupq_n_u8(0x0F);
            let mask2 = vdupq_n_u8(0x03);
            let bias = vdupq_n_s8(32);

            let mut isum = vdupq_n_s32(0);

            // Process 256 values in 2 chunks of 128
            for j in 0..2 {
                let base = j * 128;
                let ql_p = ql.add(base / 2);       // 64 bytes of ql per 128 values
                let qh_p = qh.add(base / 4);       // 32 bytes of qh per 128 values
                let q8_p = q8.add(base) as *const i8;
                let sc_p = sc.add(j * 8);           // 8 scales per 128 values

                // Load 64 bytes of ql (covers 128 lower nibbles)
                // First 32 bytes → values 0..31 (low nibble) and values 64..95 (high nibble)
                // Next 32 bytes → values 32..63 (low nibble) and values 96..127 (high nibble)

                // Load qh: 32 bytes covering 128 upper 2-bit values
                let qh0 = vld1q_u8(qh_p);        // qh[0..15]
                let qh1 = vld1q_u8(qh_p.add(16)); // qh[16..31]

                // === Group 0: values 0..31 ===
                {
                    let ql_v = vld1q_u8(ql_p);        // ql[0..15]
                    let ql_v2 = vld1q_u8(ql_p.add(16)); // ql[16..31]
                    // lower nibble of ql
                    let q_lo0 = vandq_u8(ql_v, mask4);
                    let q_lo1 = vandq_u8(ql_v2, mask4);
                    // bits 4-5 from qh: (qh & 3) << 4
                    let qh_lo0 = vshlq_n_u8(vandq_u8(qh0, mask2), 4);
                    let qh_lo1 = vshlq_n_u8(vandq_u8(qh1, mask2), 4);
                    // Combine and subtract bias (32)
                    let v0 = vsubq_s8(vreinterpretq_s8_u8(vorrq_u8(q_lo0, qh_lo0)), bias);
                    let v1 = vsubq_s8(vreinterpretq_s8_u8(vorrq_u8(q_lo1, qh_lo1)), bias);

                    // Load Q8 values
                    let y0 = vld1q_s8(q8_p);
                    let y1 = vld1q_s8(q8_p.add(16));

                    // Scale: sc[0] for first 16, sc[1] for next 16
                    let s0 = *sc_p as i32;
                    let s1 = *sc_p.add(1) as i32;
                    let p0 = vdot_s32(vdupq_n_s32(0), v0, y0);
                    let p1 = vdot_s32(vdupq_n_s32(0), v1, y1);
                    isum = vaddq_s32(isum, vmulq_n_s32(p0, s0));
                    isum = vaddq_s32(isum, vmulq_n_s32(p1, s1));
                }

                // === Group 1: values 32..63 ===
                {
                    let ql_v = vld1q_u8(ql_p.add(32));
                    let ql_v2 = vld1q_u8(ql_p.add(48));
                    let q_lo0 = vandq_u8(ql_v, mask4);
                    let q_lo1 = vandq_u8(ql_v2, mask4);
                    // bits 4-5 from qh: ((qh >> 2) & 3) << 4
                    let qh_sh0 = vshlq_n_u8(vandq_u8(vshrq_n_u8(qh0, 2), mask2), 4);
                    let qh_sh1 = vshlq_n_u8(vandq_u8(vshrq_n_u8(qh1, 2), mask2), 4);
                    let v0 = vsubq_s8(vreinterpretq_s8_u8(vorrq_u8(q_lo0, qh_sh0)), bias);
                    let v1 = vsubq_s8(vreinterpretq_s8_u8(vorrq_u8(q_lo1, qh_sh1)), bias);

                    let y0 = vld1q_s8(q8_p.add(32));
                    let y1 = vld1q_s8(q8_p.add(48));

                    let s0 = *sc_p.add(2) as i32;
                    let s1 = *sc_p.add(3) as i32;
                    let p0 = vdot_s32(vdupq_n_s32(0), v0, y0);
                    let p1 = vdot_s32(vdupq_n_s32(0), v1, y1);
                    isum = vaddq_s32(isum, vmulq_n_s32(p0, s0));
                    isum = vaddq_s32(isum, vmulq_n_s32(p1, s1));
                }

                // === Group 2: values 64..95 (high nibble of ql[0..31]) ===
                {
                    let ql_v = vld1q_u8(ql_p);
                    let ql_v2 = vld1q_u8(ql_p.add(16));
                    let q_hi0 = vshrq_n_u8(ql_v, 4);
                    let q_hi1 = vshrq_n_u8(ql_v2, 4);
                    // bits 4-5 from qh: ((qh >> 4) & 3) << 4
                    let qh_sh0 = vshlq_n_u8(vandq_u8(vshrq_n_u8(qh0, 4), mask2), 4);
                    let qh_sh1 = vshlq_n_u8(vandq_u8(vshrq_n_u8(qh1, 4), mask2), 4);
                    let v0 = vsubq_s8(vreinterpretq_s8_u8(vorrq_u8(q_hi0, qh_sh0)), bias);
                    let v1 = vsubq_s8(vreinterpretq_s8_u8(vorrq_u8(q_hi1, qh_sh1)), bias);

                    let y0 = vld1q_s8(q8_p.add(64));
                    let y1 = vld1q_s8(q8_p.add(80));

                    let s0 = *sc_p.add(4) as i32;
                    let s1 = *sc_p.add(5) as i32;
                    let p0 = vdot_s32(vdupq_n_s32(0), v0, y0);
                    let p1 = vdot_s32(vdupq_n_s32(0), v1, y1);
                    isum = vaddq_s32(isum, vmulq_n_s32(p0, s0));
                    isum = vaddq_s32(isum, vmulq_n_s32(p1, s1));
                }

                // === Group 3: values 96..127 (high nibble of ql[32..63]) ===
                {
                    let ql_v = vld1q_u8(ql_p.add(32));
                    let ql_v2 = vld1q_u8(ql_p.add(48));
                    let q_hi0 = vshrq_n_u8(ql_v, 4);
                    let q_hi1 = vshrq_n_u8(ql_v2, 4);
                    // bits 4-5 from qh: ((qh >> 6) & 3) << 4
                    let qh_sh0 = vshlq_n_u8(vandq_u8(vshrq_n_u8(qh0, 6), mask2), 4);
                    let qh_sh1 = vshlq_n_u8(vandq_u8(vshrq_n_u8(qh1, 6), mask2), 4);
                    let v0 = vsubq_s8(vreinterpretq_s8_u8(vorrq_u8(q_hi0, qh_sh0)), bias);
                    let v1 = vsubq_s8(vreinterpretq_s8_u8(vorrq_u8(q_hi1, qh_sh1)), bias);

                    let y0 = vld1q_s8(q8_p.add(96));
                    let y1 = vld1q_s8(q8_p.add(112));

                    let s0 = *sc_p.add(6) as i32;
                    let s1 = *sc_p.add(7) as i32;
                    let p0 = vdot_s32(vdupq_n_s32(0), v0, y0);
                    let p1 = vdot_s32(vdupq_n_s32(0), v1, y1);
                    isum = vaddq_s32(isum, vmulq_n_s32(p0, s0));
                    isum = vaddq_s32(isum, vmulq_n_s32(p1, s1));
                }
            }

            sum += d * vaddvq_s32(isum) as f32;
        }

        Ok(sum)
    }
}

#[inline(always)]
pub(crate) fn vec_dot_q5k_q8k(n: usize, xs: &[BlockQ5K], ys: &[BlockQ8K]) -> Result<f32> {
    BlockQ5K::vec_dot_unopt(n, xs, ys)
}

#[inline(always)]
pub(crate) fn vec_dot_q3k_q8k(n: usize, xs: &[BlockQ3K], ys: &[BlockQ8K]) -> Result<f32> {
    BlockQ3K::vec_dot_unopt(n, xs, ys)
}

#[inline(always)]
pub(crate) fn vec_dot_q2k_q8k(n: usize, xs: &[BlockQ2K], ys: &[BlockQ8K]) -> Result<f32> {
    BlockQ2K::vec_dot_unopt(n, xs, ys)
}
