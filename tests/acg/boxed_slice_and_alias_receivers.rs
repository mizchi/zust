// Receivers of crypto-bigint's kinds: a boxed slice's as_mut / as_ref, an integer alias's constant, a generic type's
// associated constant whose instance the inference gives, and a nested constant beside a module's f64::consts path.
use core::f64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limb(pub u64);
impl Limb {
    pub const MAX: Self = Limb(u64::MAX);
}

pub type Word = u64;

pub struct BoxedUint {
    limbs: Box<[Limb]>,
}
impl BoxedUint {
    fn set_zero(&mut self) {
        self.limbs.as_mut().fill(Limb(0));
    }
    fn flip(&mut self) {
        self.limbs.as_mut().reverse();
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Uint<const LIMBS: usize> {
    limbs: [Limb; LIMBS],
}
impl<const LIMBS: usize> Uint<LIMBS> {
    pub const MAX: Self = Self { limbs: [Limb::MAX; LIMBS] };
    pub const BITS: u32 = 64 * LIMBS as u32;
    pub const fn shr_vartime(&self, shift: u32) -> Self {
        let mut limbs = self.limbs;
        let mut i = 0;
        while i < LIMBS {
            limbs[i] = Limb(limbs[i].0 >> (shift % 64));
            i += 1;
        }
        Self { limbs }
    }
    pub const fn bitand(&self, rhs: &Self) -> Self {
        let mut limbs = self.limbs;
        let mut i = 0;
        while i < LIMBS {
            limbs[i] = Limb(self.limbs[i].0 & rhs.limbs[i].0);
            i += 1;
        }
        Self { limbs }
    }
}

fn mask<const S: usize>(mi: Uint<S>, shift: u32) -> Uint<S> {
    mi.bitand(&Uint::MAX.shr_vartime(Uint::<S>::BITS - shift))
}

pub const fn lower_bound(exp: f64) -> f64 {
    const LN_2: f64 = f64::consts::LN_2;
    const C1: f64 = LN_2;
    exp * C1
}
pub const fn half(exp: f64) -> f64 {
    const LN_2: f64 = 0.5;
    exp * LN_2
}

fn main() {
    let mut b = BoxedUint { limbs: vec![Limb(3), Limb(4), Limb(5)].into_boxed_slice() };
    b.flip();
    let first = b.limbs.as_ref().first().copied();
    let mut c: Box<[Limb]> = vec![Limb(7); 2].into_boxed_slice();
    c.as_mut().swap(0, 1);
    c.as_mut().iter_mut().for_each(|l| l.0 += 1);
    let n = c.as_ref().len();
    println!("{:?} {:?} {:?} {}", b.limbs, first, c, n);
    b.set_zero();
    println!("{:?}", b.limbs);

    let radix: u32 = 10;
    println!("{} {} {:?}", Word::MAX.ilog(radix.into()), Word::MAX.max(radix.into()), Word::MIN.checked_add(radix.into()));

    println!("{:?}", mask(Uint::<2> { limbs: [Limb(7), Limb(9)] }, 120));
    println!("{} {}", lower_bound(2.0), half(2.0));
}
