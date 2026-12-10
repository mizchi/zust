// A derive's compile-time assertions: several `const _: fn() = || { .. };` in one module (bytemuck's Zeroable and Pod
// on one type), each a closure given a callable body of its own
#[derive(Clone, Copy)]
struct G {
    a: f32,
}

const _: fn() = || {
    let _ = G { a: 1.0 };
};
const _: fn() = || {
    let _: [u8; 0] = [];
};
const _: fn() = || {};

mod inner {
    const _: fn() = || {
        let _ = 1u8;
    };
    pub fn f() -> u8 {
        3
    }
}

fn main() {
    println!("{}", G { a: 2.5 }.a);
    println!("{}", inner::f());
}
