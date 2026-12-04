struct Table { bytes: [u8; 4] }
impl Table {
    const fn new(start: u8) -> Self {
        let mut bytes = [0u8; 4];
        let mut i = 0;
        while i < bytes.len() {
            bytes[i] = start.wrapping_add(i as u8);
            i += 1;
        }
        Self { bytes }
    }
}

struct Pair { left: u8, right: u8 }
impl Pair {
    const fn new(x: u8, y: u8) -> Self {
        Self { right: x + 2, left: y + 1 }
    }
    const fn high_bits(x: u8) -> u8 { !x >> 4 }
}

struct Wrapped<T> { value: T }
impl<T> Wrapped<T> {
    const fn new(value: T) -> Self { Self { value } }
}

static TABLE: Table = Table::new(254);
static PAIR: Pair = Pair::new(3, 7);
static HIGH: u8 = Pair::high_bits(0);
static WRAPPED: Wrapped<u8> = Wrapped::new(19);

fn main() {
    println!("{:?} {} {} {} {}", TABLE.bytes, PAIR.left, PAIR.right, HIGH, WRAPPED.value);
}
