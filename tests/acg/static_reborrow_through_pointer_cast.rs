// A static reference to another static through raw pointer casts, `&*(P as *const Inner as *const Outer)` of a
// `#[repr(transparent)]` newtype (curve25519-dalek's `RISTRETTO_BASEPOINT_TABLE`, a view of
// `ED25519_BASEPOINT_TABLE`): a reference to the same place, through a reference static or a static itself
#[derive(Debug)]
pub struct Inner(pub [u64; 3]);

static INNER: Inner = Inner([1, 2, 3]);
pub static A: &Inner = &INNER;

#[derive(Debug)]
#[repr(transparent)]
pub struct Outer(pub Inner);

pub static B: &Outer = unsafe { &*(A as *const Inner as *const Outer) };
pub static C: &Outer = unsafe { &*(&INNER as *const Inner as *const Outer) };
pub static D: &Outer = unsafe { &*((A as *const Inner) as *const Outer) };

fn main() {
    println!("{:?} {:?} {:?} {:?}", A, B, C, D);
    let same = |o: &Outer| core::ptr::eq(A as *const Inner, o as *const Outer as *const Inner);
    println!("{} {} {}", same(B), same(C), same(D));
    println!("{}", B.0.0.iter().sum::<u64>());
}
