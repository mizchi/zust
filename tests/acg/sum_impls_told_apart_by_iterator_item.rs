use std::iter::Sum;
#[derive(Clone, Copy, Debug)]
pub struct D { pub x: f64 }
impl Sum for D {
    fn sum<I>(iter: I) -> Self where I: Iterator<Item = Self> { D { x: iter.map(|d| d.x).sum() } }
}
impl<'a> Sum<&'a D> for D {
    fn sum<I>(iter: I) -> Self where I: Iterator<Item = &'a D> { D { x: iter.map(|d| d.x).sum::<f64>() + 100.0 } }
}
#[derive(Clone, Copy, Debug)]
pub struct G<T> { pub x: T }
impl<T: Copy + Sum> Sum for G<T> {
    fn sum<I>(iter: I) -> Self where I: Iterator<Item = Self> { G { x: iter.map(|d| d.x).sum() } }
}
impl<'a, T: 'a + Copy + Sum> Sum<&'a G<T>> for G<T> {
    fn sum<I>(iter: I) -> Self where I: Iterator<Item = &'a G<T>> { G { x: iter.map(|d| d.x).sum() } }
}
fn main() {
    let d = D { x: 1.5 };
    let v: D = [d, d].iter().sum();
    let w: D = vec![d, d].into_iter().sum();
    println!("{:?} {:?}", v, w);
    let g = G { x: 2.5f64 };
    let v: G<f64> = [g, g].iter().sum();
    let w = vec![g, g].into_iter().sum::<G<f64>>();
    println!("{:?} {:?}", v, w);
}
