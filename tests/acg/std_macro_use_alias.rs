// `use core::debug_assert as safety_assert;`: a std macro under another name (data-encoding).
use core::debug_assert as safety_assert;
use std::println as say;
mod inner {
    use core::assert_eq as same;
    pub fn f(x: u8) -> u8 { same!(x, 3); super::safety_assert!(x < 9, "small {}", x); x + 1 }
}
fn chunk(x: &[u8], n: usize, i: usize) -> &[u8] {
    safety_assert!((i + 1) * n <= x.len());
    &x[i * n..(i + 1) * n]
}
fn main() {
    say!("{:?} {}", chunk(&[1, 2, 3, 4], 2, 1), inner::f(3));
}
