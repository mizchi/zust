// #477 review, round 2: a bound with trait arguments picks its impl for `T::make`; a
// supertrait's default through `dyn`
trait Pick<A> {
    fn make() -> A;
}
struct S;
impl S {
    #[allow(dead_code)]
    fn make() -> bool { true }
}
impl Pick<u8> for S {
    fn make() -> u8 { 1 }
}
impl Pick<u16> for S {
    fn make() -> u16 { 2 }
}
fn invoke<T: Pick<u16>>() -> u16 {
    let v = T::make();
    v
}
trait A {
    fn hi(&self) -> &'static str { "a" }
}
trait B: A {}
impl<T: ?Sized> A for &T {}
struct D;
impl A for D {}
impl B for D {}
fn main() {
    println!("{}", invoke::<S>());
    let d: &dyn B = &D;
    println!("{}", d.hi());
}
