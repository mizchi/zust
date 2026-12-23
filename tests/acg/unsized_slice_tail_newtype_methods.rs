// A newtype of an unsized slice, `struct UintRef { limbs: [Limb] }` (crypto-bigint's), whose tail field is the
// receiver of a trait's method implemented for `[T]` (`lo.limbs.ct_assign(&other.limbs, c)`): the field is borrowed
// as the method's self takes it. And `other.as_ref()` of a parameter bounded `Rhs: AsRef<UintRef>` at an instance
// whose type has several AsRef impls (`Limb`, also `AsRef<[Limb]>`): the bound's, `&UintRef`.
use std::ops::Index;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Limb(u64);

pub trait CtAssign<Rhs: ?Sized = Self> {
    fn ct_assign(&mut self, src: &Rhs, choice: bool);
}

pub trait CtAssignSlice: CtAssign + Sized {
    fn ct_assign_slice(dst: &mut [Self], src: &[Self], choice: bool) {
        for (a, b) in dst.iter_mut().zip(src) {
            a.ct_assign(b, choice);
        }
    }
}

impl CtAssign for Limb {
    fn ct_assign(&mut self, src: &Self, choice: bool) {
        if choice {
            *self = *src;
        }
    }
}

impl CtAssignSlice for Limb {}

impl<T: CtAssignSlice> CtAssign for [T] {
    fn ct_assign(&mut self, src: &[T], choice: bool) {
        T::ct_assign_slice(self, src, choice);
    }
}

pub trait CtEq<Rhs: ?Sized = Self> {
    fn ct_eq(&self, other: &Rhs) -> bool;
}

impl CtEq for Limb {
    fn ct_eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<T: CtEq> CtEq for [T] {
    fn ct_eq(&self, other: &[T]) -> bool {
        self.len() == other.len() && self.iter().zip(other).all(|(a, b)| a.ct_eq(b))
    }
}

#[repr(transparent)]
pub struct UintRef {
    limbs: [Limb],
}

impl UintRef {
    pub const fn new(limbs: &[Limb]) -> &Self {
        unsafe { &*(limbs as *const [Limb] as *const UintRef) }
    }

    pub const fn new_mut(limbs: &mut [Limb]) -> &mut Self {
        unsafe { &mut *(limbs as *mut [Limb] as *mut UintRef) }
    }

    pub const fn nlimbs(&self) -> usize {
        self.limbs.len()
    }

    pub const fn split_at(&self, mid: usize) -> (&Self, &Self) {
        let (a, b) = self.limbs.split_at(mid);
        (UintRef::new(a), UintRef::new(b))
    }

    pub const fn split_at_mut(&mut self, mid: usize) -> (&mut Self, &mut Self) {
        let (a, b) = self.limbs.split_at_mut(mid);
        (UintRef::new_mut(a), UintRef::new_mut(b))
    }

    pub fn is_zero(&self) -> bool {
        self.limbs.iter().all(|l| l.0 == 0)
    }

    pub fn set_zero_if(&mut self, choice: bool) {
        let mut i = 0;
        while i < self.limbs.len() {
            if choice {
                self.limbs[i] = Limb(0);
            }
            i += 1;
        }
    }
}

impl AsRef<UintRef> for UintRef {
    fn as_ref(&self) -> &Self {
        self
    }
}

impl AsRef<[Limb]> for Limb {
    fn as_ref(&self) -> &[Limb] {
        std::slice::from_ref(self)
    }
}

impl AsRef<UintRef> for Limb {
    fn as_ref(&self) -> &UintRef {
        UintRef::new(std::slice::from_ref(self))
    }
}

impl Index<usize> for UintRef {
    type Output = Limb;
    fn index(&self, index: usize) -> &Limb {
        self.limbs.index(index)
    }
}

impl CtAssign for UintRef {
    fn ct_assign(&mut self, other: &Self, choice: bool) {
        assert!(self.nlimbs() >= other.nlimbs());
        let (lo, hi) = self.split_at_mut(other.nlimbs());
        lo.limbs.ct_assign(&other.limbs, choice);
        hi.set_zero_if(choice);
    }
}

impl<Rhs: AsRef<UintRef> + ?Sized> CtEq<Rhs> for UintRef {
    fn ct_eq(&self, other: &Rhs) -> bool {
        let rhs = other.as_ref();
        let overlap = if self.nlimbs() < rhs.nlimbs() { self.nlimbs() } else { rhs.nlimbs() };
        let (lhs, lhs_over) = self.split_at(overlap);
        let (rhs, rhs_over) = rhs.split_at(overlap);
        lhs.limbs.ct_eq(&rhs.limbs) && lhs_over.is_zero() && rhs_over.is_zero()
    }
}

// (a sized one too: `o.as_ref()` of `T: AsRef<R2>` at T = L, whose other impl is AsRef<[u64]>)
pub struct L(u64);
pub struct R2(u64);

impl AsRef<[u64]> for L {
    fn as_ref(&self) -> &[u64] {
        std::slice::from_ref(&self.0)
    }
}

impl AsRef<R2> for L {
    fn as_ref(&self) -> &R2 {
        unsafe { &*(self as *const L as *const R2) }
    }
}

impl AsRef<R2> for R2 {
    fn as_ref(&self) -> &R2 {
        self
    }
}

impl R2 {
    fn split_at(&self, m: usize) -> (u64, u64) {
        (self.0 + m as u64, self.0)
    }
}

fn first<T: AsRef<R2> + ?Sized>(o: &T) -> u64 {
    let r = o.as_ref();
    r.split_at(1).0
}

fn main() {
    let mut a = [Limb(1), Limb(2), Limb(3)];
    let b = [Limb(7), Limb(8)];
    UintRef::new_mut(&mut a).ct_assign(UintRef::new(&b), true);
    println!("{:?} {}", a, UintRef::new(&a)[1].0);
    let mut kept = [Limb(4), Limb(5)];
    UintRef::new_mut(&mut kept).ct_assign(UintRef::new(&b[..1]), false);
    println!("{:?}", kept);

    let c = [Limb(7), Limb(8), Limb(0)];
    let d = [Limb(7), Limb(9)];
    let r = UintRef::new(&c);
    println!("{} {} {}", r.ct_eq(UintRef::new(&b)), r.ct_eq(UintRef::new(&d)), r.ct_eq(r));
    println!("{} {}", UintRef::new(&[Limb(7), Limb(0)]).ct_eq(&Limb(7)), UintRef::new(&d).ct_eq(&Limb(7)));
    println!("{} {}", first(&L(3)), first(&R2(5)));
}
