// A closure with two or more parameters matched as `$f:expr` (tiny-skia 0.12's `blend_fn!(clear, |_, _, _, _| ..)`):
// the commas between its parameters end neither the fragment nor a list of fragments. A closure without parameters
// before one with them (libm 0.2's `select_once! { init: || { .. }, call: |p: Func| .. }`): `||` starts no list
#[derive(Default, Clone, Copy, Debug)]
struct F(f32);
struct P {
    r: F,
    dr: F,
}
macro_rules! blend_fn {
    ($name:ident, $f:expr) => {
        fn $name(p: &mut P) {
            p.r = $f(p.r, p.dr);
        }
    };
}
blend_fn!(clear, |_, _| F::default());
blend_fn!(keep, |s, _| s);
blend_fn!(sum, |s: F, d: F| F(s.0 + d.0));
macro_rules! pair {
    ($f:expr, $g:expr) => {
        ($f(1, 2), $g(3))
    };
}
macro_rules! select_once {
    (init: $init:expr, call: $call:expr,) => {{
        let f: fn(i32) -> i32 = $init();
        $call(f)
    }};
}
fn double(x: i32) -> i32 {
    x * 2
}
fn main() {
    let mut p = P { r: F(1.0), dr: F(2.0) };
    keep(&mut p);
    println!("{:?}", p.r);
    sum(&mut p);
    println!("{:?}", p.r);
    clear(&mut p);
    println!("{:?}", p.r);
    let (a, b) = pair!(move |x: i32, y: i32| x * 10 + y, |z: i32| z | 4);
    println!("{a} {b} {}", true || false);
    let c = select_once! {
        init: || { if a > 0 { double } else { double } },
        call: |f: fn(i32) -> i32| f(21) > 40 || false,
    };
    println!("{c}");
}
