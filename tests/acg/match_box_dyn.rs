fn boxed(n: u8) -> Box<dyn Iterator<Item = u8>> {
    Box::new(std::iter::once(n))
}

fn main() {
    let first: Vec<u8> = [true, false]
        .into_iter()
        .flat_map(|left| match left {
            true => boxed(7),
            false => Box::new(std::iter::once(9)),
        })
        .collect();
    let second: Vec<u8> = [true, false]
        .into_iter()
        .flat_map(|left| match left {
            true => Box::new(std::iter::once(11)),
            false => boxed(13),
        })
        .collect();
    println!("{first:?} {second:?}");
}
