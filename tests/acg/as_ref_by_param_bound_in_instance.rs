// `other.as_ref()` of `other: &Rhs` with `Rhs: AsRef<UintRef> + ?Sized`, in the instance at Rhs = UintRef, whose
// impls are `AsRef<[Limb]>` and `AsRef<UintRef>`: the bound's, as rustc's lookup in the generic body (crypto-bigint's
// `impl<Rhs: AsRef<UintRef> + ?Sized> CtEq<Rhs> for UintRef`)
use std::ptr;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limb(pub u64);
#[derive(Clone, Copy, Debug)]
pub struct Choice(u8);
impl Choice {
    pub const fn and(self, o: Choice) -> Choice { Choice(self.0 & o.0) }
}
pub trait CtAssign {
    fn ct_assign(&mut self, other: &Self, choice: Choice);
}
pub trait CtAssignSlice: CtAssign + Sized {}
impl CtAssign for Limb {
    fn ct_assign(&mut self, other: &Self, choice: Choice) {
        if choice.0 == 1 { *self = *other; }
    }
}
impl CtAssignSlice for Limb {}
impl<T: CtAssignSlice> CtAssign for [T] {
    fn ct_assign(&mut self, other: &Self, choice: Choice) {
        for (a, b) in self.iter_mut().zip(other) {
            a.ct_assign(b, choice);
        }
    }
}
pub trait CtEq<Rhs: ?Sized = Self> {
    fn ct_eq(&self, other: &Rhs) -> Choice;
}
impl CtEq for Limb {
    fn ct_eq(&self, other: &Self) -> Choice { Choice((self.0 == other.0) as u8) }
}
impl<T: CtEq> CtEq for [T] {
    fn ct_eq(&self, other: &Self) -> Choice {
        let mut c = Choice((self.len() == other.len()) as u8);
        for (a, b) in self.iter().zip(other) {
            c = c.and(a.ct_eq(b));
        }
        c
    }
}
#[repr(transparent)]
pub struct UintRef {
    pub(crate) limbs: [Limb],
}
impl UintRef {
    pub const fn new(limbs: &[Limb]) -> &Self {
        unsafe { &*(ptr::from_ref(limbs) as *const UintRef) }
    }
    pub const fn new_mut(limbs: &mut [Limb]) -> &mut Self {
        unsafe { &mut *(ptr::from_mut(limbs) as *mut UintRef) }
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
    pub fn is_zero(&self) -> Choice {
        Choice(self.limbs.iter().all(|l| l.0 == 0) as u8)
    }
    pub fn conditional_set_zero(&mut self, choice: Choice) {
        if choice.0 == 1 { for l in &mut self.limbs { *l = Limb(0); } }
    }
}
impl AsRef<[Limb]> for UintRef {
    fn as_ref(&self) -> &[Limb] { &self.limbs }
}
impl AsRef<[Limb]> for Limb {
    fn as_ref(&self) -> &[Limb] { std::slice::from_ref(self) }
}
impl AsRef<UintRef> for Limb {
    fn as_ref(&self) -> &UintRef { UintRef::new(std::slice::from_ref(self)) }
}
impl AsRef<UintRef> for UintRef {
    fn as_ref(&self) -> &Self { self }
}
impl CtAssign for UintRef {
    fn ct_assign(&mut self, other: &Self, choice: Choice) {
        assert!(self.nlimbs() >= other.nlimbs());
        let (lo, hi) = self.split_at_mut(other.nlimbs());
        for (a, b) in lo.limbs.iter_mut().zip(other.limbs.iter()) {
            a.ct_assign(b, choice);
        }
        hi.conditional_set_zero(choice);
    }
}
impl<Rhs: AsRef<UintRef> + ?Sized> CtEq<Rhs> for UintRef {
    fn ct_eq(&self, other: &Rhs) -> Choice {
        let rhs = other.as_ref();
        let overlap = if self.nlimbs() < rhs.nlimbs() { self.nlimbs() } else { rhs.nlimbs() };
        let (lhs, lhs_over) = self.split_at(overlap);
        let (rhs, rhs_over) = rhs.split_at(overlap);
        let mut c = Choice(1);
        for (a, b) in lhs.limbs.iter().zip(rhs.limbs.iter()) {
            c = c.and(a.ct_eq(b));
        }
        c.and(lhs_over.is_zero()).and(rhs_over.is_zero())
    }
}
fn main() {
    let mut a = [Limb(1), Limb(2), Limb(3)];
    let b = [Limb(7), Limb(8)];
    UintRef::new_mut(&mut a).ct_assign(UintRef::new(&b), Choice(1));
    println!("{:?}", a);
    let c = [Limb(7), Limb(8), Limb(0), Limb(0)];
    println!("{:?} {:?}", UintRef::new(&a).ct_eq(UintRef::new(&c)), UintRef::new(&b).ct_eq(UintRef::new(&a[..1])));
}
