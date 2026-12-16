//! 少量像素热循环的手写 SIMD/分块实现（x86_64 SSE2 为基线，AVX2 运行期检测）。

/// 是否存在 alpha != 255 的像素（预乘 BGRA，每像素 4 字节）。
pub fn has_non_opaque_px(buf: &[u8]) -> bool {
    let bytes = buf.len() & !3;
    if bytes == 0 {
        return false;
    }
    #[cfg(target_arch = "x86_64")]
    {
        if is_x86_feature_detected!("avx2") {
            // SAFETY: 已检测 AVX2；按 32 字节块读取，尾部回退标量。
            unsafe {
                if has_non_opaque_avx2(&buf[..bytes]) {
                    return true;
                }
            }
            return false;
        }
        unsafe { has_non_opaque_sse2(&buf[..bytes]) }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        buf[..bytes].as_chunks::<4>().0.iter().any(|p| p[3] != 255)
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
unsafe fn has_non_opaque_sse2(buf: &[u8]) -> bool {
    use std::arch::x86_64::*;
    let n = buf.len() / 4;
    let p = buf.as_ptr();
    let ff = _mm_set1_epi32(-1);
    let mut i = 0usize;
    while i + 4 <= n {
        let v = _mm_loadu_si128(p.add(i * 4) as *const __m128i);
        let eq = _mm_cmpeq_epi32(v, ff);
        if _mm_movemask_ps(_mm_castsi128_ps(eq)) != 0b1111 {
            return true;
        }
        i += 4;
    }
    while i < n {
        if *p.add(i * 4 + 3) != 255 {
            return true;
        }
        i += 1;
    }
    false
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn has_non_opaque_avx2(buf: &[u8]) -> bool {
    use std::arch::x86_64::*;
    let n = buf.len() / 4;
    let p = buf.as_ptr();
    let ff = _mm256_set1_epi32(-1);
    let mut i = 0usize;
    while i + 8 <= n {
        let v = _mm256_loadu_si256(p.add(i * 4) as *const __m256i);
        let eq = _mm256_cmpeq_epi32(v, ff);
        if _mm256_movemask_ps(_mm256_castsi256_ps(eq)) != 0xFF {
            return true;
        }
        i += 8;
    }
    while i < n {
        if *p.add(i * 4 + 3) != 255 {
            return true;
        }
        i += 1;
    }
    if i < n {
        return has_non_opaque_sse2(std::slice::from_raw_parts(p, buf.len()));
    }
    false
}
