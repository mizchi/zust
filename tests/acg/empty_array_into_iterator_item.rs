struct Arguments(Vec<u32>);

impl Arguments {
    fn new<P, R>(params: P, results: R) -> Self
    where
        P: IntoIterator<Item = u32>,
        R: IntoIterator<Item = u32>,
    {
        let mut items: Vec<_> = params.into_iter().collect();
        items.extend(results);
        Self(items)
    }
}

fn main() {
    let make = Arguments::new;
    println!("{:?}", make([7u32], []).0);
    println!("{:?}", (Arguments::new)([], [8u32]).0);
}
