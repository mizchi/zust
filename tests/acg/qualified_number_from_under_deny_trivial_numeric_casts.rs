// `<u16 as From<u8>>::from(x)` is std's widening conversion: no cast of the program's, so
// `#![deny(trivial_numeric_casts)]` has nothing to report (the source already a u8, a literal, or a local)
#![deny(trivial_numeric_casts)]

fn widen(b: u8) -> u16 {
    <u16 as From<u8>>::from(b)
}

fn main() {
    let x = <u16 as From<u8>>::from(6u8);
    let y = <u32 as From<u16>>::from(7);
    let z = <u64 as From<u8>>::from(widen(200) as u8);
    println!("{} {} {} {}", x, y, z, widen(255) + 1);
}
