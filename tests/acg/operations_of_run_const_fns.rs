// The operations a `const fn` of an array's length may have, where only running it gives the length: integers of each
// width and sign, 128-bit ones, floats, a recursion, a slice of structs, a byte string and an early return
struct Counter {
    at: i64,
    steps: usize,
}

impl Counter {
    const fn new(at: i64) -> Counter {
        Counter { at, steps: 0 }
    }

    /// Counts down to zero, so that the evaluator does not read the length from the arguments
    const fn run(mut self) -> usize {
        while self.at > 0 {
            self.at -= 1;
            self.steps += 1;
        }
        self.steps
    }
}

const fn signed(x: i8, y: i32) -> i64 {
    ((x as i32 / 3) * y % 100) as i64 + (x >> 2) as i64 + (y.wrapping_shl(3) >> 1) as i64
}

const fn wide(x: u128) -> i64 {
    let product = x * 0x1_0000_0000_0000_0001;
    ((product >> 64) as u64 % 1000 + (product % 7) as u64) as i64
}

const fn bits(x: u32) -> i64 {
    (x.rotate_left(7).leading_zeros() + x.count_ones() + (x.swap_bytes() & 0xff) + (!x).trailing_zeros()) as i64
}

const fn float(x: f64, y: f32) -> i64 {
    ((x * 2.5 - 1.0) / 0.5 + y as f64) as i64
}

const fn fibonacci(n: u32) -> i64 {
    if n < 2 {
        return n as i64;
    }
    fibonacci(n - 1) + fibonacci(n - 2)
}

#[derive(Clone, Copy)]
struct Part {
    name: &'static [u8],
    weight: u16,
}

const PARTS: &[Part] = &[
    Part {
        name: b"one",
        weight: 3,
    },
    Part {
        name: b"three",
        weight: 500,
    },
];

const fn parts(parts: &[Part]) -> i64 {
    let mut total = 0;
    let mut k = 0;
    while k < parts.len() {
        let Part { name, weight } = parts[k];
        total += name.len() as i64 * weight as i64 + name[name.len() - 1] as i64;
        k += 1;
    }
    total
}

struct Lengths {
    signed: [u8; Counter::new(signed(-77, 45)).run() + 1],
    wide: [u8; Counter::new(wide(12_345_678_901_234_567_890)).run()],
    bits: [u8; Counter::new(bits(0x00f0_1207)).run()],
    float: [u8; Counter::new(float(10.25, 0.5)).run()],
    fibonacci: [u8; Counter::new(fibonacci(15)).run()],
    parts: [u8; Counter::new(parts(PARTS)).run()],
}

fn main() {
    let l: Lengths = unsafe { std::mem::zeroed() };
    println!("{} {} {}", l.signed.len(), l.wide.len(), l.bits.len());
    println!("{} {} {}", l.float.len(), l.fibonacci.len(), l.parts.len());
}
