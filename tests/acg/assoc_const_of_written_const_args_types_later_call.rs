// `Uint::<2>::ZERO` (a generic type's associated const, its const argument written) is that instance's, so a call
// whose const arguments only a later use tells (`make(3)`, then `l0.add(&z0.0)`) learns them from it; also with the
// argument an enclosing fn's own const parameter (`Uint::<HALF>::ZERO`, crypto-bigint's karatsuba `reduce`)
#[derive(Clone, Copy, Debug)]
pub struct Uint<const N: usize> {
    pub limbs: [u64; N],
}

impl<const N: usize> Uint<N> {
    pub const ZERO: Self = Self { limbs: [0; N] };
    pub const ONE: Self = {
        let mut limbs = [0; N];
        limbs[0] = 1;
        Self { limbs }
    };

    pub const fn add(&self, rhs: &Self) -> Self {
        let mut limbs = self.limbs;
        let mut i = 0;
        while i < N {
            limbs[i] += rhs.limbs[i];
            i += 1;
        }
        Uint { limbs }
    }
}

pub const fn make<const A: usize, const B: usize>(x: u64) -> (Uint<A>, Uint<B>) {
    (Uint { limbs: [x; A] }, Uint { limbs: [x + 1; B] })
}

pub const fn reduce<const HALF: usize>() -> Uint<HALF> {
    let z0 = make(3);
    let (mut l0, l1) = (Uint::<HALF>::ZERO, Uint::<HALF>::ONE);
    l0 = l0.add(&z0.0);
    l1.add(&z0.1).add(&l0)
}

struct Pair<T> {
    a: T,
    b: T,
}

impl<T: Copy + Default> Pair<T> {
    const EMPTY: Option<T> = None;
}

fn main() {
    let z0 = make(3);
    let l0 = Uint::<2>::ZERO;
    let t = l0.add(&z0.0);
    let u = Uint::<3>::ONE.add(&z0.1);
    println!("{:?} {:?}", t, u);
    println!("{:?}", reduce::<2>());
    const R: Uint<4> = reduce::<4>();
    println!("{:?}", R.limbs);
    let mut e = Pair::<u8>::EMPTY;
    let p = Pair { a: 7, b: 9 };
    if e.is_none() {
        e = Some(p.a);
    }
    println!("{:?} {}", e, p.b);
}
