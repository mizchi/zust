use std::num::{NonZeroU16, NonZeroU64};

#[derive(Debug)]
enum MemoryLimit {
    Bytes(NonZeroU64),
    Unlimited,
}

struct Config {
    port: NonZeroU16,
}

// The literals of an array take the element type from `contains`'s argument.
fn valid_depth(depth_bits: u8) -> bool {
    [8, 10, 12].contains(&depth_bits)
}

fn known_port(port: u16) -> bool {
    [80, 443, 8080].contains(&port)
}

fn main() {
    println!("{} {} {}", valid_depth(10), valid_depth(9), known_port(443));
    let big: u16 = 300;
    println!("{}", [44_000, 300].contains(&big));

    // A flat_map closure's array: its literals are the collected element type.
    let palette: Vec<u8> = (0..=255).flat_map(|i| [i, i, i]).collect();
    println!("{} {:?}", palette.len(), &palette[762..]);
    let pairs: Vec<u16> = [1000, 2000].into_iter().flat_map(|i| [i, i + 1]).collect();
    println!("{:?}", pairs);
    let flat: Vec<u8> = (0..2).map(|i| [i, 200]).flatten().collect();
    println!("{:?}", flat);

    // An integer literal's try_into a NonZero<P>: the literal is a P.
    let limit = MemoryLimit::Bytes(50_000_000.try_into().unwrap());
    println!("{:?} {:?}", limit, MemoryLimit::Unlimited);
    let config = Config { port: 8080.try_into().unwrap() };
    println!("{}", config.port);
    let zero: Result<NonZeroU64, _> = 0.try_into();
    println!("{}", zero.is_err());
}
