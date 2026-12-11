// A trait method can need an impl parameter named only by a callable bound.
trait Cardinality {
    fn element_size(&self) -> usize;
}

struct Map<F>(F);

impl<F: Fn(u8) -> R, R> Cardinality for Map<F> {
    fn element_size(&self) -> usize {
        std::mem::size_of::<R>()
    }
}

fn main() {
    let mapped = Map(|value: u8| u64::from(value) * 3);
    assert_eq!(mapped.element_size(), 8);
}
