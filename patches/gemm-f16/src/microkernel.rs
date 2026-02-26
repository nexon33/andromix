#[allow(dead_code)]
mod v128_common {
    pub mod f16 {
        pub type T = half::f16;
        pub const N: usize = 8;
        pub type Pack = [T; N];

        #[inline(always)]
        pub unsafe fn splat(value: T) -> Pack {
            [value, value, value, value, value, value, value, value]
        }
    }
}

// The neonfp16 kernels require the `fp16` CPU feature (AArch64 ARMv8.2+
// with +fullfp16). The gemm_f16 crate detects this at runtime via
// `is_aarch64_feature_detected!("fp16")`. We guard all fp16 NEON code
// behind `cfg(target_feature = "fp16")` so that on targets where the
// assembler does not support these instructions (e.g. Termux without
// +fullfp16), the module provides scalar stubs and the dispatch in
// gemm.rs falls back to the scalar gemm_basic path.
#[cfg(target_arch = "aarch64")]
pub mod neonfp16 {
    pub mod f16 {
        pub use super::super::v128_common::f16::*;

        // Constants required by gemm.rs dispatch even in the scalar path.
        pub const MR_DIV_N: usize = 2;
        pub const NR: usize = 8;

        #[cfg(target_feature = "fp16")]
        mod neon_impl {
            use super::*;
            use core::mem::transmute;
            use gemm_common::simd::aarch64::*;

            #[inline(always)]
            pub unsafe fn mul(lhs: Pack, rhs: Pack) -> Pack {
                transmute(vmulq_f16(transmute(lhs), transmute(rhs)))
            }
            #[inline(always)]
            pub unsafe fn add(lhs: Pack, rhs: Pack) -> Pack {
                transmute(vaddq_f16(transmute(lhs), transmute(rhs)))
            }
            #[inline(always)]
            pub unsafe fn mul_add(a: Pack, b: Pack, c: Pack) -> Pack {
                transmute(vfmaq_f16(transmute(c), transmute(a), transmute(b)))
            }
            #[inline(always)]
            pub unsafe fn scalar_mul(lhs: T, rhs: T) -> T {
                transmute(multiply_f16_fp16(transmute(lhs), transmute(rhs)))
            }
            #[inline(always)]
            pub unsafe fn scalar_add(lhs: T, rhs: T) -> T {
                transmute(add_f16_fp16(transmute(lhs), transmute(rhs)))
            }
            #[inline(always)]
            pub unsafe fn scalar_mul_add(a: T, b: T, c: T) -> T {
                transmute(fmaq_f16(transmute(c), transmute(a), transmute(b)))
            }
            #[inline(always)]
            pub unsafe fn mul_add_lane<const LANE: i32>(a: Pack, b: Pack, c: Pack) -> Pack {
                transmute(vfmaq_laneq_f16::<LANE>(transmute(c), transmute(a), transmute(b)))
            }

            #[inline(always)]
            pub unsafe fn load<const N_PACKS: usize>(dst: *mut Pack, src: *const T) {
                for i in 0..N_PACKS {
                    *dst.add(i) = *(src.add(i * N) as *const Pack);
                }
            }

            microkernel!(["neon,fp16"], 4, x1x1, 1, 1);
            microkernel!(["neon,fp16"], 4, x1x2, 1, 2);
            microkernel!(["neon,fp16"], 4, x1x3, 1, 3);
            microkernel!(["neon,fp16"], 4, x1x4, 1, 4);
            microkernel!(["neon,fp16"], 4, x1x5, 1, 5);
            microkernel!(["neon,fp16"], 4, x1x6, 1, 6);
            microkernel!(["neon,fp16"], 4, x1x7, 1, 7);
            microkernel!(["neon,fp16"], 4, x1x8, 1, 8, 1, 8);
            microkernel!(["neon,fp16"], 4, x2x1, 2, 1);
            microkernel!(["neon,fp16"], 4, x2x2, 2, 2);
            microkernel!(["neon,fp16"], 4, x2x3, 2, 3);
            microkernel!(["neon,fp16"], 4, x2x4, 2, 4);
            microkernel!(["neon,fp16"], 4, x2x5, 2, 5);
            microkernel!(["neon,fp16"], 4, x2x6, 2, 6);
            microkernel!(["neon,fp16"], 4, x2x7, 2, 7);
            microkernel!(["neon,fp16"], 4, x2x8, 2, 8, 1, 8);

            microkernel_fn_array! {
                [x1x1, x1x2, x1x3, x1x4, x1x5, x1x6, x1x7, x1x8,],
                [x2x1, x2x2, x2x3, x2x4, x2x5, x2x6, x2x7, x2x8,],
            }
        }

        // Scalar path: used when +fp16 target feature is absent.
        // UKR and the simd ops are provided in a compatible interface
        // so that gemm.rs compiles regardless of feature availability.
        #[cfg(not(target_feature = "fp16"))]
        mod neon_impl {
            use super::*;

            #[inline(always)]
            pub unsafe fn mul(lhs: Pack, rhs: Pack) -> Pack {
                core::array::from_fn(|i| half::f16::from_f32(lhs[i].to_f32() * rhs[i].to_f32()))
            }
            #[inline(always)]
            pub unsafe fn add(lhs: Pack, rhs: Pack) -> Pack {
                core::array::from_fn(|i| half::f16::from_f32(lhs[i].to_f32() + rhs[i].to_f32()))
            }
            #[inline(always)]
            pub unsafe fn mul_add(a: Pack, b: Pack, c: Pack) -> Pack {
                core::array::from_fn(|i| half::f16::from_f32(a[i].to_f32().mul_add(b[i].to_f32(), c[i].to_f32())))
            }
            #[inline(always)]
            pub unsafe fn scalar_mul(lhs: T, rhs: T) -> T {
                half::f16::from_f32(lhs.to_f32() * rhs.to_f32())
            }
            #[inline(always)]
            pub unsafe fn scalar_add(lhs: T, rhs: T) -> T {
                half::f16::from_f32(lhs.to_f32() + rhs.to_f32())
            }
            #[inline(always)]
            pub unsafe fn scalar_mul_add(a: T, b: T, c: T) -> T {
                half::f16::from_f32(a.to_f32().mul_add(b.to_f32(), c.to_f32()))
            }
            #[inline(always)]
            pub unsafe fn mul_add_lane<const LANE: i32>(a: Pack, b: Pack, c: Pack) -> Pack {
                let b_lane = b[LANE as usize];
                core::array::from_fn(|i| half::f16::from_f32(a[i].to_f32().mul_add(b_lane.to_f32(), c[i].to_f32())))
            }

            #[inline(always)]
            pub unsafe fn load<const N_PACKS: usize>(dst: *mut Pack, src: *const T) {
                for i in 0..N_PACKS {
                    *dst.add(i) = *(src.add(i * N) as *const Pack);
                }
            }

            microkernel!(["neon"], 4, x1x1, 1, 1);
            microkernel!(["neon"], 4, x1x2, 1, 2);
            microkernel!(["neon"], 4, x1x3, 1, 3);
            microkernel!(["neon"], 4, x1x4, 1, 4);
            microkernel!(["neon"], 4, x1x5, 1, 5);
            microkernel!(["neon"], 4, x1x6, 1, 6);
            microkernel!(["neon"], 4, x1x7, 1, 7);
            microkernel!(["neon"], 4, x1x8, 1, 8, 1, 8);
            microkernel!(["neon"], 4, x2x1, 2, 1);
            microkernel!(["neon"], 4, x2x2, 2, 2);
            microkernel!(["neon"], 4, x2x3, 2, 3);
            microkernel!(["neon"], 4, x2x4, 2, 4);
            microkernel!(["neon"], 4, x2x5, 2, 5);
            microkernel!(["neon"], 4, x2x6, 2, 6);
            microkernel!(["neon"], 4, x2x7, 2, 7);
            microkernel!(["neon"], 4, x2x8, 2, 8, 1, 8);

            microkernel_fn_array! {
                [x1x1, x1x2, x1x3, x1x4, x1x5, x1x6, x1x7, x1x8,],
                [x2x1, x2x2, x2x3, x2x4, x2x5, x2x6, x2x7, x2x8,],
            }
        }

        pub use neon_impl::*;
    }
}

#[cfg(target_arch = "aarch64")]
pub mod amx {
    pub mod f16 {
        pub type T = half::f16;
        pub const N: usize = 32;

        microkernel_amx!(f16, ["neon"], 4, x1x32, 1, 32, 1, 32);

        microkernel_fn_array! {
            [x1x32,x1x32,x1x32,x1x32,x1x32,x1x32,x1x32,x1x32,
             x1x32,x1x32,x1x32,x1x32,x1x32,x1x32,x1x32,x1x32,
             x1x32,x1x32,x1x32,x1x32,x1x32,x1x32,x1x32,x1x32,
             x1x32,x1x32,x1x32,x1x32,x1x32,x1x32,x1x32,x1x32,],
        }
    }
}
