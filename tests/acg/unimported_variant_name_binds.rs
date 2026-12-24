// A name that is only a variant of an enum of another module, which no `use` brings in, is no variant in a
// pattern: `let D = ..` binds (curve25519-dalek's ristretto/elligator.rs `let D = &(..) * &(..)` beside the avx2
// backend's `enum Lanes { C, D, AB, .. }`). A block's own `use Lanes::*;` still makes the variants patterns there.
#![allow(non_snake_case)]

mod avx {
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub enum Lanes {
        C,
        D,
        AB,
    }

    pub fn pick(l: Lanes) -> u8 {
        use Lanes::*;
        match l {
            C => 1,
            D => 2,
            AB => 3,
        }
    }

    pub fn pick2(l: Lanes) -> u8 {
        use self::Lanes::{C, D};
        if l == C {
            10
        } else if l == D {
            20
        } else {
            30
        }
    }

    pub fn all() -> [Lanes; 3] {
        [Lanes::C, Lanes::D, Lanes::AB]
    }
}

mod field {
    #[derive(Debug, Clone, Copy)]
    pub struct F(pub u64);

    pub fn ratio(n: F, d: F) -> u64 {
        let N = n.0 * 3;
        let D = d.0 + 1;
        let C = (N, D);
        C.0 / C.1
    }
}

fn main() {
    let D = 5u32;
    let AB = [1, 2];
    println!("{} {:?} {}", D, AB, field::ratio(field::F(8), field::F(3)));
    println!("{} {}", avx::pick(avx::Lanes::D), avx::pick2(avx::Lanes::AB));
    for l in avx::all() {
        print!("{} {} ", avx::pick(l), avx::pick2(l));
    }
    println!();
}
