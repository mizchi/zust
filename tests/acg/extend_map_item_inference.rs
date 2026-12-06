struct Entry<T>(u32, std::marker::PhantomData<T>);

impl<T> Entry<T> {
    fn new(id: u32) -> Self {
        Entry(id, std::marker::PhantomData)
    }
}

fn entries<T>() -> Vec<Entry<T>> {
    let mut values = Vec::with_capacity(3);
    values.extend((0u32..2).map(Entry::new));
    values.push(Entry::new(2));
    values
}

fn fallible(input: Vec<u32>) -> Vec<Result<(u32, usize), &'static str>> {
    let mut out: Vec<Result<(u32, usize), &'static str>> = Vec::new();
    out.extend(input.into_iter().map(|x| Ok((x, 3usize))));
    out
}

fn main() {
    println!("{} {:?}", entries::<u8>()[1].0, fallible(vec![7u32]));
}
