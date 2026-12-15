// A closure with two or more parameters matched as `$f:expr` (tiny-skia 0.12's `blend_fn!(clear, |_, _, _, _| ..)`):
// the commas between its parameters end neither the fragment nor a list of fragments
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
}
