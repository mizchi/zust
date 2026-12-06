struct Raw([u8; 3]);

impl Raw {
    const fn make(x: u8) -> Self {
        Self([31, x, 33])
    }
}

const fn next(x: u8) -> u8 {
    x + 1
}

macro_rules! invoke {
    ($call:expr, $arg:expr) => { ($call)($arg) };
}

static RAW: Raw = invoke!(Raw::make, 32);
static NEXT: u8 = invoke!(next, 36);

mod nested {
    pub struct Tuple(pub u8);
}

static TUPLE: nested::Tuple = (nested::Tuple)(41);

fn main() {
    println!("{:?} {} {}", RAW.0, NEXT, TUPLE.0);
}
