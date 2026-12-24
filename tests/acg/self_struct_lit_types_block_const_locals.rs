// An associated const's block initializer that builds `Self { .. }` from its locals: the locals take the impl type's
// field types (`let mut limbs = [0; 3];` is `[u64; 3]` by `Self { limbs }`), of a generic impl too (crypto-bigint's
// `Uint::ONE`) and of a trait impl's const
#[derive(Clone, Copy, Debug)]
pub struct Uint {
    pub limbs: [u64; 3],
}

impl Uint {
    pub const ONE: Self = {
        let mut limbs = [0; 3];
        limbs[0] = 1;
        Self { limbs }
    };
    pub const MAX: Self = {
        let limbs = [!0; 3];
        Self { limbs }
    };
}

#[derive(Clone, Copy, Debug)]
pub struct G<const N: usize> {
    pub limbs: [u64; N],
}

impl<const N: usize> G<N> {
    pub const TWO: Self = {
        let mut limbs = [0; N];
        limbs[0] = 2;
        Self { limbs }
    };
}

trait Unit {
    const UNIT: Self;
}

struct P {
    x: u8,
    y: i64,
}

impl Unit for P {
    const UNIT: Self = {
        let x = 200;
        let y = -1 << 40;
        Self { x, y }
    };
}

fn main() {
    println!("{:?} {:?}", Uint::ONE, Uint::MAX);
    println!("{:?}", G::<3>::TWO);
    let g: G<2> = G::TWO;
    println!("{:?}", g.limbs);
    let p = P::UNIT;
    println!("{} {}", p.x, p.y);
}
