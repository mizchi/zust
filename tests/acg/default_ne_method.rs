#[derive(Default)]
struct V<T>(T);
impl<T: PartialEq> PartialEq<Self> for V<T> {
    fn eq(&self, r: &Self) -> bool {
        self.0 == r.0
    }
}
type D = V<f64>;
fn main() {
    let a = V(2.0f64);
    println!("{}", a.ne(&D::default()));
}
