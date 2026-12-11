// Resolve a callable's item type when the caller has no expected result type.
trait Source {
    type Item;

    fn item(self) -> Self::Item;
}

struct Mapped<F>(F);

impl<F: Fn(u8) -> R, R> Source for Mapped<F> {
    type Item = F::Output;

    fn item(self) -> Self::Item {
        (self.0)(7)
    }
}

fn main() {
    let output = Mapped(|value: u8| vec![u32::from(value) * 2]).item();
    assert_eq!(output.len(), 1);
    assert_eq!(output[0], 14);
}
