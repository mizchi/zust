struct Entry(u32);

impl Entry {
    fn new() -> Self { Self(7) }
}

fn main() {
    let mut values = Vec::<Entry>::new();
    values.resize_with(2, Entry::new);
    let mut next = 10;
    values.resize_with(4, || {
        next += 1;
        Entry(next)
    });
    println!("{} {} {} {} {}", values.len(), values[0].0, values[2].0, values[3].0, next);
    values.resize_with(4, || panic!("called when the length stays the same"));
    values.resize_with(1, || panic!("called while shrinking"));
    println!("{} {}", values.len(), values[0].0);
}
