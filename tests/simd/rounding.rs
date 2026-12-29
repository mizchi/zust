// `floor` / `ceil` of floats (packed, and the scalar forms: b's lane 0 into a's lanes) and `rcp_ps`, whose bits rustc's
// builds take from the CPU: checked within its error, 1.5 * 2^-12 (issue #30; pathfinder_simd)
use std::arch::x86_64::*;

fn lanes(v: __m128) -> [f32; 4] {
    let mut out = [0.0; 4];
    unsafe { _mm_storeu_ps(out.as_mut_ptr(), v) };
    out
}

fn lanes8(v: __m256) -> [f32; 8] {
    let mut out = [0.0; 8];
    unsafe { _mm256_storeu_ps(out.as_mut_ptr(), v) };
    out
}

fn lanes_pd(v: __m128d) -> [f64; 2] {
    let mut out = [0.0; 2];
    unsafe { _mm_storeu_pd(out.as_mut_ptr(), v) };
    out
}

fn lanes4_pd(v: __m256d) -> [f64; 4] {
    let mut out = [0.0; 4];
    unsafe { _mm256_storeu_pd(out.as_mut_ptr(), v) };
    out
}

#[target_feature(enable = "avx2,fma")]
fn run() {
    for v in [
        [1.5f32, -1.5, 0.0, -0.0],
        [0.5, -0.5, 2.5, -2.5],
        [f32::INFINITY, f32::NEG_INFINITY, 8388607.5, -8388607.5],
        [1e30, -1e30, 1e-40, -1e-40],
    ] {
        let x = _mm_setr_ps(v[0], v[1], v[2], v[3]);
        println!("floor {:?} ceil {:?}", lanes(_mm_floor_ps(x)), lanes(_mm_ceil_ps(x)));
        let a = _mm_setr_ps(9.25, 8.25, 7.25, 6.25);
        println!("floor_ss {:?} ceil_ss {:?}", lanes(_mm_floor_ss(a, x)), lanes(_mm_ceil_ss(a, x)));
        let y = _mm_setr_pd(v[0] as f64 * 1.25, v[1] as f64 * 1.25);
        println!("floor_pd {:?} ceil_pd {:?}", lanes_pd(_mm_floor_pd(y)), lanes_pd(_mm_ceil_pd(y)));
        let b = _mm_setr_pd(9.25, 8.25);
        println!("floor_sd {:?} ceil_sd {:?}", lanes_pd(_mm_floor_sd(b, y)), lanes_pd(_mm_ceil_sd(b, y)));
        let x = _mm256_setr_ps(v[0], v[1], v[2], v[3], v[3], v[2], v[1], v[0]);
        println!("floor {:?} ceil {:?}", lanes8(_mm256_floor_ps(x)), lanes8(_mm256_ceil_ps(x)));
        let y = _mm256_setr_pd(v[0] as f64, v[1] as f64, v[2] as f64 * 0.75, v[3] as f64);
        println!("floor_pd {:?} ceil_pd {:?}", lanes4_pd(_mm256_floor_pd(y)), lanes4_pd(_mm256_ceil_pd(y)));
    }
    let nan = _mm_set1_ps(f32::NAN);
    println!("{} {}", lanes(_mm_floor_ps(nan))[2].is_nan(), lanes(_mm_ceil_ps(nan))[0].is_nan());
    let near = |given: f32, of: f32| (given * of - 1.0).abs() <= 1.5 / 4096.0;
    let v = [3.0f32, -7.0, 0.001, 1e20];
    let r = lanes(_mm_rcp_ps(_mm_setr_ps(v[0], v[1], v[2], v[3])));
    println!("{:?}", [near(r[0], v[0]), near(r[1], v[1]), near(r[2], v[2]), near(r[3], v[3])]);
    let r = lanes8(_mm256_rcp_ps(_mm256_setr_ps(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 0.0)));
    println!("{:?} {}", (0..7).map(|i| near(r[i], i as f32 + 1.0)).collect::<Vec<_>>(), r[7]);
}

fn main() {
    unsafe { run() }
}
