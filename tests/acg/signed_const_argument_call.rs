struct Level<const N: i32>;
struct Unit<T>(T);

impl Unit<u8> {
    const fn base() -> i32 { 4 }
}

impl Unit<u16> {
    const fn base() -> i32 { 9 }
}

impl<const N: i32> Level<N> {
    fn level() -> i32 { N }
}

fn main() {
    let u8_level = Level::<{ -Unit::<u8>::base() + 1 }>::level();
    let u16_level = Level::<{ Unit::<u16>::base() - 1 }>::level();
    println!("{u8_level} {u16_level}");
}
