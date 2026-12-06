struct Limited<const WIDTH: usize>;

impl Limited<0> {
    const fn value(input: &str) -> usize { input.len() + 31 }
}

struct Choice<T>(T);

impl<T> Choice<T> {
    const fn new(value: T) -> Self { Self(value) }
}

impl Choice<u8> {
    const fn value() -> usize { 41 }
    const fn width(&self) -> u8 { self.0 + 1 }
    const fn nonzero(&self) -> bool { self.0 != 0 }
}

impl Choice<u16> {
    const fn value() -> usize { 51 }
    const fn width(&self) -> u16 { self.0 + 2 }
}

struct BitLength<T = usize>(T);

impl<T> BitLength<T> {
    const fn from_bits(bits: T) -> Self { Self(bits) }
}

impl BitLength<usize> {
    const fn bytes(&self) -> usize {
        let round_up = ((self.0 >> 2) | (self.0 >> 1) | self.0) & 1;
        self.0 / 8 + round_up
    }
}

struct Buffer([u8; BitLength::from_bits(113).bytes()]);
struct Present([u8; Choice::new(255).nonzero() as usize]);

static FIRST: [u8; Limited::value("")] = [1; 31];
static SECOND: usize = Choice::<u8>::value();
static THIRD: usize = Choice::<u16>::value();
static FOURTH: u16 = Choice::<u16>::new(511).width();

fn main() {
    println!("{} {} {} {} {}", FIRST.len(), SECOND, THIRD, FOURTH, Buffer([0; 15]).0.len());
    println!("{}", Present([0]).0.len());
}
