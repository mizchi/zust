// `<u32>::from(x)` / `u32::from(x)` where the program implements a trait with a `from` for u32 (num-traits' NumCast) that is not in scope: std's From, a cast (#318)
mod cast {
    pub trait NumCast: Sized {
        fn from(n: u64) -> Option<Self>;
    }
    impl NumCast for u32 {
        fn from(n: u64) -> Option<u32> {
            if n <= u32::MAX as u64 { Some(n as u32) } else { None }
        }
    }
}

mod pow {
    pub fn pow_u8(base: u32, rhs: u8) -> u32 {
        u32::pow(base, <u32>::from(rhs))
    }
    pub fn pow_u16(base: u32, rhs: u16) -> u32 {
        base.pow(u32::from(rhs))
    }
}

fn main() {
    use cast::NumCast;
    println!("{} {:?} {}", pow::pow_u8(3, 4), <u32 as NumCast>::from(7), pow::pow_u16(2, 3));
}
