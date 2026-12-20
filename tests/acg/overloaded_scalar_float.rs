use std::ops::Add;
struct V<T>(T);
impl<T: Add<Output = T>> Add<V<T>> for V<T> {
    type Output = V<T>;
    fn add(self, r: V<T>) -> Self {
        V(self.0 + r.0)
    }
}
impl<T: Add<Output = T>> Add<T> for V<T> {
    type Output = V<T>;
    fn add(self, r: T) -> Self {
        V(self.0 + r)
    }
}
fn main() {
    let v = V(1.0f32);
    let b = v + 0.5;
    println!("{}", b.0);
}
