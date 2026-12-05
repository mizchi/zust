// A glob's unit variant beside a struct of the same name with named fields: through a `use` with an attribute, and
// in a comparison after a `<` that is no generic list (`0 < u8::MAX && order == Acquire`)
mod m {
    #[allow(dead_code)]
    pub struct Acquire { pub n: u8 }
    use std::sync::atomic::Ordering::*;
    use std::sync::atomic::Ordering;
    pub fn f() -> bool {
        let order: Ordering = Acquire;
        0 < u8::MAX && order == Acquire
    }
}
mod n {
    #[allow(dead_code)]
    pub struct Acquire { pub n: u8 }
}
#[allow(dead_code)]
enum E { V, W }
#[allow(unused_imports)]
use E::*;
#[allow(dead_code)]
struct V { x: u8 }
fn main() {
    let e = V;
    println!("{} {} {}", matches!(e, E::V), m::f(), n::Acquire { n: 1 }.n);
}
