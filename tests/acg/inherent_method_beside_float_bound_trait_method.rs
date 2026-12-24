trait Float: Copy { fn sqrt(self) -> Self; }
impl Float for f64 { fn sqrt(self) -> Self { f64::sqrt(self) } }
#[derive(Clone, Copy, Debug)]
struct Complex<T> { re: T, im: T }
impl<T: Copy + std::ops::Neg<Output = T>> Complex<T> {
    fn conj(&self) -> Self { Complex { re: self.re, im: -self.im } }
}
trait ComplexFloat: Copy {
    fn conj(self) -> Self;
    fn tag(self) -> &'static str { "float" }
}
impl<T: Float + std::ops::Neg<Output = T>> ComplexFloat for Complex<T> {
    fn conj(self) -> Self { Complex { re: self.re.sqrt(), im: -self.im } }
}
fn main() {
    let a = Complex { re: 3i32, im: 4 };
    println!("{:?}", a.conj());
    let b = Complex { re: 4.0f64, im: 1.0 };
    println!("{:?} {}", b.conj(), b.tag());
}
