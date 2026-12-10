use std::ops::Add;
#[derive(Clone, Copy, Debug)]
struct Rect<T> { left: T, right: T }
impl<T, U> Rect<T> where T: Add<Output = U> + Copy + Clone {
    fn horizontal_axis_sum(&self) -> U { self.left + self.right }
}
trait MaybeMath<In, Out> { fn maybe_sub(self, rhs: In) -> Out; }
impl MaybeMath<Option<f32>, Option<f32>> for Option<f32> {
    fn maybe_sub(self, rhs: Option<f32>) -> Option<f32> { match (self, rhs) { (Some(l), Some(r)) => Some(l - r), (Some(l), None) => Some(l), _ => None } }
}
impl MaybeMath<f32, Option<f32>> for Option<f32> {
    fn maybe_sub(self, rhs: f32) -> Option<f32> { self.map(|v| v - rhs) }
}
fn main() {
    let m = Rect { left: 1.0f32, right: 2.0 };
    let s = m.horizontal_axis_sum(); let x = Some(10.0f32).maybe_sub(s);
    println!("{:?}", x);
}
