struct Sample<A>(Vec<A>);
impl<A> std::ops::Deref for Sample<A> {
    type Target = [A];
    fn deref(&self) -> &[A] {
        &self.0
    }
}
enum Curve<X, Y> {
    Points { x: X, y: Y },
}
use Curve::Points;
trait Plot<T> {
    fn plot<F: FnOnce(i32)>(&mut self, t: T, f: F);
}
impl<X: IntoIterator, Y: IntoIterator> Plot<Curve<X, Y>> for i32 {
    fn plot<F: FnOnce(i32)>(&mut self, t: Curve<X, Y>, f: F) {
        let Curve::Points { x, y } = t;
        f(x.into_iter().zip(y).count() as i32);
    }
}
fn main() {
    let values = vec![3.0f64, 4.0];
    let scaled_y = &Sample(values.clone());
    1i32.plot(
        Points {
            x: 1..(values.len() + 1),
            y: scaled_y.as_ref(),
        },
        |n| println!("{}", n),
    );
}
