/* What rt.h and vm.h use of Arm's vector instructions, for processors without them. Only what is used, and exactly as Arm does it. */
#include <emmintrin.h>
#include <nmmintrin.h>
typedef __m128i uint8x16_t, uint16x8_t, uint32x4_t, uint64x2_t; typedef u64 uint8x8_t, uint64x1_t; typedef u64 uint16x4_t; typedef f64 float64x1_t;
#define S_ static inline __attribute__((always_inline, unused))
S_ __m128i vld1q_u8(const u8 *p) { return _mm_loadu_si128((const __m128i *)p); }
S_ __m128i vld1q_u16(const u16 *p) { return _mm_loadu_si128((const __m128i *)p); }
S_ __m128i vld1q_u64(const u64 *p) { return _mm_loadu_si128((const __m128i *)p); }
S_ void vst1q_u8(u8 *p, __m128i x) { _mm_storeu_si128((__m128i *)p, x); }
S_ void vst1q_u32(u32 *p, __m128i x) { _mm_storeu_si128((__m128i *)p, x); }
S_ void vst1q_u64(u64 *p, __m128i x) { _mm_storeu_si128((__m128i *)p, x); }
S_ void vst1_u8(u8 *p, u64 x) { memcpy(p, &x, 8); }
S_ __m128i vdupq_n_u64(u64 x) { return _mm_set1_epi64x((i64)x); }
S_ __m128i vld1q_dup_u8(const u8 *p) { return _mm_set1_epi8((char)*p); }
S_ __m128i veorq_u8(__m128i a, __m128i b) { return _mm_xor_si128(a, b); }
S_ __m128i vorrq_u8(__m128i a, __m128i b) { return _mm_or_si128(a, b); }
#define vreinterpretq_u32_u8(x) (x)
S_ bool any_(__m128i x) { return _mm_movemask_epi8(_mm_cmpeq_epi8(x, _mm_setzero_si128())) != 0xFFFF; }
/* How they are used: whether anything is set at all, and whether a unit is 128 or more. */
S_ u32 vmaxvq_u32(__m128i x) { return any_(x); }
S_ u32 vmaxvq_u8(__m128i x) { return _mm_movemask_epi8(x) ? 128 : 0; }
S_ u32 vmaxvq_u16(__m128i x) { return any_(_mm_and_si128(x, _mm_set1_epi16((short)0xFF80))) ? 128 : 0; }
S_ u64 vmovn_u16(__m128i x) { return (u64)_mm_cvtsi128_si64(_mm_packus_epi16(x, x)); } /* of units below 128 */
S_ __m128i vmovl_u8(u64 x) { return _mm_unpacklo_epi8(_mm_cvtsi64_si128((i64)x), _mm_setzero_si128()); }
#define vcreate_u8(x) (x)
S_ u64 vget_low_u16(__m128i x) { return (u64)_mm_cvtsi128_si64(x); }
S_ u64 vget_high_u16(__m128i x) { return (u64)_mm_cvtsi128_si64(_mm_unpackhi_epi64(x, x)); }
S_ __m128i vmovl_u16(u64 x) { return _mm_unpacklo_epi16(_mm_cvtsi64_si128((i64)x), _mm_setzero_si128()); }
S_ u32 __crc32cd(u32 c, u64 x) { return (u32)_mm_crc32_u64(c, x); }
/* To an integer, stopping at the ends of the range, and 0 for NaN. */
S_ i64 vcvtd_s64_f64(f64 x) { i64 i = _mm_cvttsd_si64(_mm_set_sd(x)); return __builtin_expect(i != INT64_MIN, 1) ? i : x != x ? 0 : x > 0 ? INT64_MAX : INT64_MIN; }
#undef S_
