trait MaybeMath<In, Out> { fn maybe_max(self, rhs: In) -> Out; }
impl MaybeMath<Option<f32>, Option<f32>> for Option<f32> {
    fn maybe_max(self, rhs: Option<f32>) -> Option<f32> { match (self, rhs) { (Some(l), Some(r)) => Some(l.max(r)), (l, _) => l } }
}
impl MaybeMath<f32, Option<f32>> for Option<f32> {
    fn maybe_max(self, rhs: f32) -> Option<f32> { self.map(|v| v.max(rhs)) }
}
fn main() {
    let a: Option<f32> = Some(-3.0);
    let x = a.maybe_max(0.0);
    println!("{:?}", x);
}
