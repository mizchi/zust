struct Limited<const WIDTH: usize>;

impl Limited<0> {
    const fn value(input: &str) -> usize { input.len() + 31 }
}

struct Choice<T>(T);

impl Choice<u8> {
    const fn value() -> usize { 41 }
}

impl Choice<u16> {
    const fn value() -> usize { 51 }
}

static FIRST: [u8; Limited::value("")] = [1; 31];
static SECOND: usize = Choice::<u8>::value();
static THIRD: usize = Choice::<u16>::value();

fn main() {
    println!("{} {} {}", FIRST.len(), SECOND, THIRD);
}
