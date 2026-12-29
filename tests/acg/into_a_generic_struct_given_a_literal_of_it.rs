// exr's `IntegerBounds::from_dimensions(Vec2(0, 0))` with `size: impl Into<Vec2<usize>>`: the literal `Vec2(0, 0)`
// is a `Vec2<usize>`, which std's `impl<T> Into<T> for T` takes, beside the program's `From` impls for other types
// (a tuple)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vec2<T>(pub T, pub T);
impl<T> From<(T, T)> for Vec2<T> {
    fn from((a, b): (T, T)) -> Self { Vec2(a, b) }
}
impl<T> From<Vec2<T>> for (T, T) {
    fn from(v: Vec2<T>) -> Self { (v.0, v.1) }
}
#[derive(Debug)]
pub struct IntegerBounds { pub position: Vec2<i32>, pub size: Vec2<usize> }
impl IntegerBounds {
    pub fn new(start: impl Into<Vec2<i32>>, size: impl Into<Vec2<usize>>) -> Self {
        Self { position: start.into(), size: size.into() }
    }
    pub fn from_dimensions(size: impl Into<Vec2<usize>>) -> Self {
        Self::new(Vec2(0, 0), size)
    }
}
fn main() {
    let a = IntegerBounds::from_dimensions(Vec2(3, 4));
    let b = IntegerBounds::new(Vec2(-1, 2), (5, 6));
    let c = IntegerBounds::new((7, 8), Vec2(usize::MAX, 0));
    println!("{a:?}\n{b:?}\n{c:?}");
}
