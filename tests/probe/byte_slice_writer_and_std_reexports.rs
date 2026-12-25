// write! into a `&mut [u8]` (std::io::Write advances the reference), and std's f64::consts and str::from_utf8 reached
// through a module that re-exports std's modules (bigdecimal's `stdlib`), and a const of them that the crate root
// imports read as `super::LOG2_10` through a module's `use crate::*` (bigdecimal's arithmetic/decimal.rs)
use std::io::Write;

mod stdlib {
    pub use std::f64;
    pub use std::str;
}

use stdlib::f64::consts::{FRAC_1_PI, FRAC_2_PI, FRAC_2_SQRT_PI, FRAC_PI_8, LOG10_2, LOG2_10};

mod arith {
    #[allow(unused_imports)]
    use crate::*;
    pub mod decimal {
        pub fn count_digits(bits: u64) -> u64 {
            (bits as f64 / super::LOG2_10) as u64
        }
    }
}

fn put(mut out: &mut [u8], n: u32) -> usize {
    let before = out.len();
    write!(out, "<{}>", n).unwrap();
    writeln!(out, "{:>4}|", n * 2).unwrap();
    before - out.len()
}

fn digits(x: u64) -> u64 {
    // (bigdecimal's estimate of a power of ten's bits)
    ((x as f64) * LOG2_10).ceil() as u64
}

fn main() {
    let mut buf = [b'.'; 24];
    let n = put(&mut buf, 7);
    println!("{} {}", n, String::from_utf8_lossy(&buf));

    let mut small = [0u8; 3];
    let mut s: &mut [u8] = &mut small;
    let r = write!(s, "{}", 123456);
    println!("{} {:?}", r.is_err(), small);

    let mut b2 = [b'-'; 10];
    {
        let mut w: &mut [u8] = &mut b2[2..];
        write!(&mut w, "{}{}", 'a', 1.5).unwrap();
        println!("left {}", w.len());
    }
    println!("{}", String::from_utf8_lossy(&b2));

    let mut b3 = [0u8; 16];
    write!(&mut b3[..], "{}e{}", 12, -3).unwrap();
    let end = b3.iter().position(|&c| c == 0).unwrap();
    println!("{}", stdlib::str::from_utf8(&b3[..end]).unwrap());

    println!("{} {} {}", digits(10), digits(30), (100.0f64 / LOG2_10) as u64);
    println!("{} {}", arith::decimal::count_digits(64), arith::decimal::count_digits(1000));
    println!("{:.6} {:.6} {:.6}", FRAC_PI_8, FRAC_1_PI, FRAC_2_PI);
    println!("{:.6} {:.6} {:.6}", FRAC_2_SQRT_PI, LOG10_2, LOG2_10);
}
