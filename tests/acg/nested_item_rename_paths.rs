// a nested item's rename (two bodies with a `const MIN`) leaves a path's `$i::MIN` and a method `v.len()` alone
macro_rules! lim {
    ($f:ident, $i:ident) => {
        fn $f(x: f64) -> bool {
            const MIN: f64 = $i::MIN as f64;
            x >= MIN
        }
    };
}
lim!(ok8, i8);
lim!(ok16, i16);
fn a(v: &Vec<u8>) -> usize {
    fn len() -> usize { 7 }
    v.len() + len()
}
fn b(v: &Vec<u8>) -> usize {
    fn len() -> usize { 9 }
    let r = 0..len();
    v.len() + r.end
}
// (a module's path to its nested item is the item: `inner::Foo`, with a `Foo` in two bodies)
fn c() -> i32 {
    mod inner {
        pub struct Foo(pub i32);
    }
    struct Bar(inner::Foo);
    Bar(inner::Foo(5)).0 .0
}
fn d() -> i32 {
    struct Foo(i32);
    Foo(6).0
}
fn main() {
    println!("{} {}", c(), d());
    println!("{} {} {} {}", ok8(-128.0), ok16(-200.0), a(&vec![1]), b(&vec![1, 2]));
}
