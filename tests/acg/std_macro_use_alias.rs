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
mod local_standard_name {
    use std::assert_eq as different;
    use ::std::assert_eq as equal;
    mod std {
        pub use ::core::assert_ne as assert_eq;
    }
    pub fn run() {
        different!(1, 2);
        self::
            equal!(1, 1);
    }
}
mod code_alias {
    use std::{assert_eq as stringify, vec as values};
    pub fn run() {
        stringify!({
            macro_rules! value { () => { 7 }; }
            values![value!()]
        }, values![7]);
    }
}
mod generated_import {
    macro_rules! import_macro {
        ($root:ident, $name:ident, $alias:ident) => { use $root::$name as $alias; };
    }
    import_macro!(core, assert_eq, same);
    pub fn run() { same!(1, 1); }
}
fn chunk(x: &[u8], n: usize, i: usize) -> &[u8] {
    safety_assert!((i + 1) * n <= x.len());
    &x[i * n..(i + 1) * n]
}
fn main() {
    local_standard_name::run();
    code_alias::run();
    generated_import::run();
    assert_ne!(1, 1);
    {
        use std::{assert_ne, format as fmt};
        assert_ne!(1, 2);
        assert_eq!(fmt!("{}", 3), "3");
    }
    assert_eq!(identify!(safety_assert!(false)), "safety_assert");
    assert_eq!(stringify!(safety_assert!(false)), "safety_assert!(false)");
    assert!(stringify!(macro_rules! say { () => {} }).starts_with("macro_rules!"));
    forward!(safety_assert!(true));
    say!("{:?} {}", {
        macro_rules! value { () => { chunk(&[1, 2, 3, 4], 2, 1) } }
        value!()
    }, inner::f(3));
}
