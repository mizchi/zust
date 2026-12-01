struct A;
struct B;
struct S<T>(T);
struct D(u8);

impl S<A> {
    fn into(&mut self) -> u8 { 77 }
}
impl From<&S<A>> for D {
    fn from(_: &S<A>) -> D { D(9) }
}
impl From<&S<B>> for D {
    fn from(_: &S<B>) -> D { D(11) }
}

struct Owned;
impl Owned {
    fn into(&self) -> u8 { 77 }
}
impl From<Owned> for D {
    fn from(_: Owned) -> D { D(3) }
}
impl From<&mut Owned> for D {
    fn from(_: &mut Owned) -> D { D(5) }
}

fn targets<T: Into<u128>, U: Into<u64>>(t: T, u: U) -> (u128, u64) {
    let a = t.into();
    let b = u.into();
    (a, b)
}

fn main() {
    let mut a = S(A);
    let b = S(B);
    let from_shared: D = (&a).into();
    let from_other: D = (&b).into();
    let own = (&mut a).into();
    let mut owned = Owned;
    let value: D = Owned.into();
    let mutable: D = (&mut owned).into();
    println!("{} {} {}", value.0, mutable.0, (&owned).into());
    let (wide, narrow) = targets(1u8, 2u8);
    println!("{} {} {} {} {}", from_shared.0, from_other.0, own, wide, narrow);
}
