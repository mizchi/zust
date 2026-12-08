// A trait of the program that gives a primitive a method of a name the primitive has itself: a call is the trait's
// only in a module that has the trait in scope (declared there or imported, by name, `as _` or a glob); elsewhere it
// is the primitive's own method.
mod t {
    pub trait WrappingSub: Sized {
        fn wrapping_sub(&self, v: &Self) -> Self;
    }
    impl WrappingSub for u64 {
        fn wrapping_sub(&self, _v: &Self) -> Self {
            99
        }
    }
    pub fn inside(x: &u64) -> u64 {
        x.wrapping_sub(&1)
    }
}
mod by_name {
    use super::t::WrappingSub;
    pub fn f(x: &u64) -> u64 {
        x.wrapping_sub(&1)
    }
}
mod by_glob {
    use super::t::*;
    pub fn f(x: &u64) -> u64 {
        x.wrapping_sub(&1)
    }
}
mod anonymous {
    use super::t::WrappingSub as _;
    pub fn f(x: &u64) -> u64 {
        x.wrapping_sub(&1)
    }
}
mod elsewhere {
    pub fn f(x: &u64) -> u64 {
        x.wrapping_sub(1)
    }
    pub mod inner {
        use crate::t::WrappingSub;
        pub fn f(x: &u64) -> u64 {
            x.wrapping_sub(&2)
        }
    }
}
fn main() {
    let xs = [5u64, 7];
    let mut out = vec![];
    for x in xs.iter() {
        out.push(x.wrapping_sub(3).wrapping_sub(1));
    }
    let n = 10u64;
    println!("{:?} {} {} {} {}", out, t::inside(&n), by_name::f(&n), by_glob::f(&n), anonymous::f(&n));
    println!("{} {}", elsewhere::f(&n), elsewhere::inner::f(&n));
}
