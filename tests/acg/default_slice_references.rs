#[repr(align(32))]
struct Element(u8);

#[derive(Default)]
struct Group<'a> {
    first: &'a [Element],
    rest: [&'a [Element]; 2],
}

fn from_default<T: Default>() -> T {
    T::default()
}

fn aligned_empty(slice: &[Element]) -> bool {
    let address = slice.as_ptr() as usize;
    slice.is_empty() && address != 0 && address % 32 == 0
}

fn main() {
    let direct: &[Element] = Default::default();
    let mutable: &mut [Element] = from_default();
    let group: Group = from_default();
    println!(
        "{} {} {} {} {}",
        aligned_empty(direct),
        aligned_empty(mutable),
        aligned_empty(group.first),
        aligned_empty(group.rest[0]),
        aligned_empty(group.rest[1]),
    );
}
