trait Output { type Item: Send; }
trait Other { type Item; }
struct Wrapped<I>(I);
impl<I: Iterator + Other<Item: Send>> Output for Wrapped<I> {
    type Item = <I as Iterator>::Item;
}
fn main() {}
