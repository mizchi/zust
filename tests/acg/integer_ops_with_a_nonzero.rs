// std's `/` and `%` of an unsigned integer by a NonZero of its type and their assignments, and an integer's `|`
// with a NonZero (crypto-primes' `residue % d` of a `d: NonZero<u32>`)
use std::num::{NonZero, NonZeroU64};

fn residue(base: u32, primes: &[u32]) -> Vec<u32> {
    primes.iter().map(|&p| {
        let d = NonZero::new(p).expect("odd");
        base % d
    }).collect()
}

fn main() {
    let n = NonZero::new(7u32).unwrap();
    let x: u32 = 100;
    println!("{} {}", x % n, x / n);
    let mut c = 50u32;
    c %= n;
    let mut d = 50u32;
    d /= n;
    println!("{} {}", c, d);
    let m: NonZeroU64 = NonZero::new(3).unwrap();
    println!("{} {}", 1000u64 % m, 1000u64 / m);
    let f: usize = 17 / NonZero::new(4usize).unwrap();
    let a = 10 % n;
    println!("{} {}", f, a);
    let g = 5u8 | NonZero::new(2u8).unwrap();
    let h = -8i16 | NonZero::new(1i16).unwrap();
    println!("{} {}", g, h);
    // (the integers' own operators beside them)
    let k: u32 = 99 / 4 + 13 % 5;
    let mut l = 7u32;
    l %= 4;
    l /= 2;
    println!("{} {} {}", k, l, 6u8 | 9);
    println!("{:?}", residue(1001, &[3, 5, 7, 11, 13]));
}
