trait Number { const VALUE: usize; }
struct End;
struct Step<T>(T);
impl Number for End { const VALUE: usize = 0; }
impl<T: Number> Number for Step<T> { const VALUE: usize = T::VALUE + 1; }
type Two = Step<Step<End>>;
trait Measure { fn width(&self) -> usize; }
impl Measure for [u8; Two::VALUE] { fn width(&self) -> usize { self.len() } }
fn main() {
    let explicit = [1u8; <Two>::VALUE];
    println!("{} {}", [5u8, 9].width(), explicit.width());
}
