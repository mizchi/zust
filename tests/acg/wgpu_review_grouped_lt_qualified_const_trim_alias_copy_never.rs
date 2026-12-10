#![allow(deprecated)]
use std::fmt::Write;

mod m {
    pub struct S;
    impl S {
        pub const N: usize = 3;
    }
}

// (a grouped `<` in a signature is not a generic bracket)
fn g(x: [u8; (1 < 2) as usize]) -> [u8; { 1 }] {
    x
}

// (a qualified type's const in an array length, beside a generic parameter of the same name)
fn h<T>(_s: T) -> usize {
    let a = [0u8; crate::m::S::N];
    a.len()
}

fn w(s: &mut String) -> std::fmt::Result {
    let mut t = String::new();
    write!(t, "{}", 1)?;
    write!(s, "{}-{}", t, 2)
}

fn cp(dst: *mut u32, src: u32) {
    unsafe { dst.copy_from(&src, 1) }
}

#[allow(unreachable_code)]
fn cd(dst: *mut u32, src: u32) {
    unsafe { dst.copy_from(&src, return) }
}

fn main() {
    println!("{:?}", g([7]));
    println!("{}", h(0u8));
    let x: f64 = // value.
        1.;
    println!("{}", x);
    println!("{}", "xyabcyx".trim_left_matches(['x', 'y']));
    println!("{}", "xyabcyx".trim_right_matches(['x', 'y']));
    let mut s = String::new();
    w(&mut s).unwrap();
    println!("{}", s);
    let mut d = 0u32;
    cp(&mut d, 9);
    cd(&mut d, 5);
    println!("{}", d);
}
