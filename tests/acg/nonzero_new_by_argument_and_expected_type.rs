// `NonZero::new(lit)` among std's impls for each `NonZero<T>`: the instance the argument, the expected result or a
// later use gives, else the literal's default (i32); also in a constant's initializer (zip's `const DEFAULT: Self =
// DateTime { datepart: NonZero::new(0b0000_0000_0010_0001).unwrap(), .. }`)
use std::num::NonZero;

#[derive(Debug, Clone, Copy)]
pub struct DateTime {
    datepart: NonZero<u16>,
    timepart: u16,
}

impl DateTime {
    pub const DEFAULT: Self = DateTime {
        datepart: NonZero::new(0b0000_0000_0010_0001).unwrap(),
        timepart: 0,
    };
    fn day(&self) -> u16 {
        self.datepart.get() & 0b11111
    }
}

const N: NonZero<u64> = NonZero::new(7).unwrap();

fn main() {
    let d = DateTime::DEFAULT;
    println!("{:?} {} {}", d, d.day(), d.timepart);
    let a: Option<NonZero<u16>> = NonZero::new(5);
    let b: NonZero<u8> = NonZero::new(255).unwrap();
    let c = NonZero::new(5).unwrap();
    let e = NonZero::new(300).unwrap();
    let m: u64 = e.get() * 3;
    let z = NonZero::new(0u32);
    let ch = NonZero::new('x');
    println!("{:?} {} {} {} {} {:?} {:?}", a, b, c, std::mem::size_of_val(&c), m, z, ch);
    println!("{} {}", N, std::mem::size_of_val(&N));
    let local = DateTime { datepart: NonZero::new(33).unwrap(), timepart: 1 };
    println!("{:?}", local);
}
