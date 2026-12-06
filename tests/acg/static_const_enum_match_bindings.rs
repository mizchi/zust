struct Byte(u8);
enum Decoded {
    Value(u8),
    Missing,
}
const fn decode(value: u8) -> Decoded {
    if value == 0 {
        return Decoded::Missing;
    }
    Decoded::Value(value + 1)
}
const fn create(value: u8, offset: u8) -> Byte {
    match decode(value) {
        Decoded::Value(value) if value > offset => Byte(value + offset),
        Decoded::Value(value) => Byte(value - 1),
        Decoded::Missing => Byte(offset),
    }
}
static FIRST: Byte = create(20, 10);
static SECOND: Byte = create(10, 20);
static THIRD: Byte = create(0, 33);
fn main() {
    println!("{} {} {}", FIRST.0, SECOND.0, THIRD.0);
}
