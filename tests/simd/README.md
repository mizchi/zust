# Native SIMD (issue #30)

The IR's vectors (`Type::Vec`: 128 / 256 / 512 bits, instructions per lane shape: crates/ir's SIMD section) are
emitted natively by the Cranelift backend (the default; `crates/clif/src/simd.rs`):

- A vector is held as 128-bit Cranelift values (I8X16): one for a 128-bit vector, two for a 256-bit one. Cranelift's
  x86-64 backend has no 256-bit registers yet, so a 256-bit instruction is two SSE ones; the instructions that move
  lanes between the halves (half the lanes widened, narrowed, converted; a bitmask; lane access) are written from
  128-bit ones. A 256-bit value is two parts everywhere: parameters and results, variables, block parameters,
  loads and stores.
- Each instruction bitcasts its parts to the lane type it reads (I32X4, F32X4, ..). Cranelift's vector instructions
  have wasm's semantics (they are wasmtime's), so `core::arch::wasm32`'s intrinsics give the wasm results natively
  too (`tests/wasm.rs`'s `simd_natively_like_rustc_wasm`).
- The ISA leaves out AVX-512 (`ZUSTC_CLIF_AVX512=1` keeps it): no 512-bit registers are used, and with it Cranelift
  picks EVEX forms for some 128-bit instructions, which CPUs without AVX-512 and valgrind do not run. The other
  features are the host's (cranelift_native), as for scalar code: `_mm256_fmadd_ps` needs FMA (it is an error
  without), `f32x4_relaxed_madd` uses it when there.
- minclif has no SIMD: it rejects a function with a vector ("minclif has no SIMD yet").

## core::arch::x86_64

`__m128` / `__m128i` / `__m128d` are `Ty::Vec(128)`, the `__m256` ones `Ty::Vec(256)` (one type each: the lane type is
the intrinsic's). The intrinsics are lowered in place to IR instructions (acg/simd.rs, `x86_emit`; signatures in
sema/simd_sig.rs), with x86's semantics where they differ from the IR's (wasm's): `min` / `max` (`a < b ? a : b`),
shifts by the lane width or more, float to int conversions out of range (0x80000000), and the AVX2 instructions that
work within each 128-bit half (`_mm256_packs_epi32`). The subset, for `_mm_` (128) and `_mm256_` (256):

| kind | intrinsics |
|---|---|
| memory | `loadu` / `load` / `storeu` / `store` (`ps`, `pd`, `si128`, `si256`), `lddqu_si128` / `lddqu_si256` (unaligned), `loadl_epi64` / `storel_epi64` (the low 64 bits), `broadcast_ss` / `_sd` |
| constructors | `setzero`, `set1`, `set` / `setr` (every lane type), `set_m128` / `setr_m128` (and `i` / `d`), `cvtsi32_si128` / `cvtsi64_si128` (low lane, zero elsewhere) |
| float | `add`, `sub`, `mul`, `div`, `sqrt`, `floor`, `ceil`, `rcp_ps` (the quotient, within its error), `min`, `max`, `and`, `or`, `xor`, `andnot`, `cmpeq` .. `cmpge`, `cmp::<_CMP_*>` (all 32 predicates), `blendv`, `fmadd` / `fmsub` / `fnmadd` / `fnmsub`, `movemask`, `cvtss_f32` / `cvtsd_f64` |
| integer | `add`, `sub`, `mullo`, `adds` / `subs` (`epi` / `epu`), `avg_epu8` / `16`, `min` / `max` (`epi` / `epu`), `abs`, `and` / `or` / `xor` / `andnot`, `cmpeq`, `cmpgt`, `cmplt`, `slli` / `srli` / `srai::<N>`, `blendv_epi8`, `packs` / `packus`, `madd_epi16`, `movemask_epi8`, `testz`, `extract::<N>`, `cvtsi128_si32` / `si64` |
| conversions | `cvtepi32_ps`, `cvtepi32_pd`, `cvtps_pd`, `cvtpd_ps`, `cvttps_epi32`, `cvtps_epi32`, `cvtepi8_epi16` .. `cvtepu32_epi64` |
| F16C | `cvtph_ps` and `cvtps_ph::<_MM_FROUND_*>` for four or eight lanes, including MXCSR rounding |
| halves | `cast*` (between lane types, to the low half, from a half: zero-extended), `zext*`, `extractf128` / `extracti128::<N>`, `insertf128` / `inserti128::<N>` |
| shuffles by an immediate | `shuffle_ps` / `_pd` / `_epi32`, `shufflelo` / `shufflehi_epi16`, `unpacklo` / `unpackhi` (every lane type), `movehl_ps` / `movelh_ps`, `moveldup` / `movehdup_ps`, `movedup_pd`, `alignr_epi8`, `blend_ps` / `_pd` / `_epi16` / `_epi32`, `bslli` / `bsrli` / `slli_si128` / `srli_si128` (and `_epi128` / `_si256`), `permute_ps` / `_pd`, `permute2f128` / `permute2x128`, `permute4x64_epi64` / `_pd`, `broadcastss` / `sd` / `b` / `w` / `d` / `q` / `si128` |
| shuffles by a vector | `shuffle_epi8` (pshufb), `permutevar_ps` / `_pd`, `permutevar8x32_epi32` / `_ps` |
| horizontal | `hadd` / `hsub` (`ps`, `pd`, `epi16`, `epi32`), `hadds` / `hsubs_epi16`: the even elements op the odd ones, both picked by shuffles |
| 32 x 32 -> 64 | `mul_epu32` / `mul_epi32`: the even 32-bit lanes moved to the low half, then the IR's widening multiply (Cranelift: `pshufd` + `pmuludq` / `pmuldq`) |
| shifts by a count | `sll` / `srl` / `sra` (`epi16`, `epi32`, `epi64`): by the low 64 bits of a 128-bit count, the width or more giving 0 (or the sign); `sllv` / `srlv` / `srav` (`epi32`, `epi64`): each lane by its own count, lane by lane |
| gathers | `i32gather` / `i64gather` (`epi32`, `epi64`, `ps`, `pd`) and their `mask_` forms, `::<SCALE>`: lane by lane; a lane the mask leaves out keeps `src` and reads a scratch slot, not its address |
| masked memory | `maskload` / `maskstore` (`ps`, `pd`, `epi32`, `epi64`): lane by lane, without a branch; a lane the mask leaves out reads or writes a scratch slot, never memory |
| scalar | the `_ss` / `_sd` forms of `add`, `sub`, `mul`, `div`, `min`, `max`, `sqrt`, `floor`, `ceil`, the compares, `cmp`, the FMAs: lane 0 of the packed result into a's lanes; `load_ss` / `_sd` and `store_ss` / `_sd` read and write one element; `set_ss` / `_sd`, `move_ss` / `_sd` |
| SHA-1 | `sha1msg1_epu32`, `sha1msg2_epu32`, `sha1nexte_epu32`, `sha1rnds4_epu32::<IMM>` on 128-bit vectors, lowered to integer operations |
| SHA-256 | `sha256msg1_epu32`, `sha256msg2_epu32`, `sha256rnds2_epu32` on 128-bit vectors, lowered to integer operations |
| AES | `aesenc`, `aesenclast`, `aesdec`, `aesdeclast` (`_mm_` `si128`; VAES's `_mm256_` / `_mm512_` `epi128`, on each 128-bit part), `aesimc_si128`, `aeskeygenassist_si128::<IMM>`, lowered to byte-lane operations: SubBytes as 16 swizzles of the S-box's 16-byte rows, ShiftRows as a byte shuffle, MixColumns with xtime |
| other | `mulhi_epi16` / `epu16`, `mulhrs_epi16` (`-32768 * -32768` wraps, as pmulhrsw), `sad_epu8`, `maddubs_epi16` (saturating), `dp_ps` / `dp_pd::<IMM>` (summed in Intel's order: `(t3 + t2) + (t1 + t0)`) |

A shuffle by an immediate is a table of the elements it picks (Intel's definitions; the 256-bit forms of most work
within each 128-bit half), lowered to one 128-bit byte `Shuffle` per 128-bit half of the result, from the halves it
reads (two at a time). Cranelift lowers those masks to the instruction that does it (`pshufd`, `shufps`, `punpck*`,
`palignr`, `pblendw`, `pshuflw` / `pshufhw`; `pshufb` otherwise). A shuffle by a vector is a `Swizzle` with byte
indices computed from the lane indices (`permutevar8x32` swizzles each half and joins them).

Not in the subset: the rounding-mode forms (`round_ps::<_MM_FROUND_*>`), the other approximations (`rcp_ss`, `rsqrt_ps`), `sign_epi*`, `minpos_epu16`, `mpsadbw`, SSE4.2's string
and CRC instructions, and streaming stores. `_mm_prefetch` checks its pointer and hint constant
and evaluates its pointer argument. The backends ignore the cache hint. Selected AVX-512 integer operations work on four 128-bit parts, including
unaligned load and store, XOR, construction, extraction, and `broadcast_i32x4` (a 128-bit vector to each part). Carry-less multiplication forms an independent
polynomial product in each 128-bit lane at all three widths. The gathers and
`sllv` / `srav` are lane by lane, a few instructions per lane rather than one `vpgatherdd` / `vpsllvd`. `#[target_feature]` is accepted and changes
nothing (the intrinsics are always available). Intrinsics that read, write, or prefetch through a raw pointer need `unsafe`.
A pointer argument has its type (`*const f32`, `*mut __m128i`), with rustc's coercions (`&mut T`,
`*mut T` for `*const T`); `broadcast_ss` takes `&f32`. A call is an intrinsic only when nothing of the program has the
name: a local (a closure, a fn pointer), the program's function, a qualified path of its own (`Ops::_mm_add_ps`); and
`__m128` / `v128` are vector types only when the program has no type of the name. Another `_mm` name is an error that
says it is not in the subset.

## Tests

`tests/simd.rs` (needs a CPU with AVX2 and FMA): `x86_simd_like_rustc` checks that `sse.rs`, `avx.rs`,
`avx_usage.rs`, `shuffle.rs`, `hadd_mul.rs`, `misc.rs`, `rounding.rs`, `scalar.rs` and `shadow.rs` (the names used for the
program's own items, without SIMD) (every intrinsic above on edge cases: NaN, ±0, saturation, shifts past the width,
every comparison predicate, all 256 immediates of the 4-lane shuffles, out-of-range shuffle indices; 256-bit values
through parameters, results, branches, loops, structs, `Vec`, closures; the zustscript kernels at 8 lanes with FMA; a
4x4 transpose) print what rustc's builds print, with and without -O. `simd_errors`: what rustc rejects is rejected (a store
through `*const`, a lane index past u32, a lane out of range, a name outside the subset). `minclif_rejects_simd`. The
binaries also run clean under valgrind.

The 256-bit kernels (`avx_usage.rs`'s, 1e6 f32, -O): sum of squares 0.31 ms against rustc's 0.23 ms (AVX2) and
zustc's scalar loop's 1.07 ms; saxpy 0.53 ms against 0.48 ms.
