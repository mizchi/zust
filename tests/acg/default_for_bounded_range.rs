use std::ops::Range;

trait ArraySlots {
    type Item: Default;
    fn default_item() -> Self::Item;
}

impl<T: Default, const N: usize> ArraySlots for [T; N] {
    type Item = T;

    fn default_item() -> T {
        T::default()
    }
}

fn default_slot<A: ArraySlots>() -> A::Item {
    A::default_item()
}

struct Endpoint(u32);

impl Default for Endpoint {
    fn default() -> Self {
        Endpoint(7)
    }
}

#[derive(Default)]
struct Bounds {
    range: Range<Endpoint>,
}

fn main() {
    let numeric = default_slot::<[Range<u64>; 2]>();
    let custom = Bounds::default().range;
    println!("{} {} {} {}", numeric.start, numeric.end, custom.start.0, custom.end.0);
}
