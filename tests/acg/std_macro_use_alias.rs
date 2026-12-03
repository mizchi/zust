// `use core::debug_assert as safety_assert;`: a std macro under another name (data-encoding).
use core::debug_assert as safety_assert;
use std::println as say;
use std::assert_eq as assert_ne;
macro_rules! identify {
    ($name:ident ! ($($args:tt)*)) => { stringify!($name) };
}
macro_rules! forward {
    ($call:expr) => { $call };
}
mod inner {
    use core::assert_eq as same;
    pub fn f(x: u8) -> u8 { same!(x, 3); super::safety_assert!(x < 9, "small {}", x); x + 1 }
}
fn chunk(x: &[u8], n: usize, i: usize) -> &[u8] {
    safety_assert!((i + 1) * n <= x.len());
    &x[i * n..(i + 1) * n]
}
fn main() {
    assert_ne!(1, 1);
    {
        use std::{assert_ne, format as fmt};
        assert_ne!(1, 2);
        assert_eq!(fmt!("{}", 3), "3");
    }
    assert_eq!(identify!(safety_assert!(false)), "safety_assert");
    assert_eq!(stringify!(safety_assert!(false)), "safety_assert!(false)");
    forward!(safety_assert!(true));
    say!("{:?} {}", {
        macro_rules! value { () => { chunk(&[1, 2, 3, 4], 2, 1) } }
        value!()
    }, inner::f(3));
}
