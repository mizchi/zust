pub static mut CALLS: u32 = 0;
pub fn helper(x: i64) -> i64 { unsafe { CALLS += 1; } x * 2 }
pub fn pick<T: Copy>(v: &[T], i: usize) -> T { v[i] }
pub fn calls() -> u32 { unsafe { CALLS } }
// (`#[track_caller]`: a panic in them reports the line in the crate that called them)
#[track_caller]
pub fn nonneg(x: i64) -> i64 {
    if x < 0 {
        panic!("negative {}", x);
    }
    x
}
pub struct Gauge(pub i64);
impl Gauge {
    #[track_caller]
    pub fn check(&self) -> i64 {
        nonneg(self.0)
    }
}
