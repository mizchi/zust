fn boxed(n: u8) -> Box<dyn Iterator<Item = u8>> {
    Box::new(std::iter::once(n))
}

fn boxed_opaque() -> Box<impl std::fmt::Debug + ?Sized> {
    let value: Box<dyn std::fmt::Debug> = Box::new([7]);
    value
}

fn boxed_opaque_iter() -> Box<impl Iterator<Item = u8> + ?Sized> {
    boxed(17)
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
    println!("{:?}", boxed_opaque());
    println!("{}", boxed_opaque_iter().next().unwrap());
}
