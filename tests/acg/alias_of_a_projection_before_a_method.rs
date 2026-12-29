// An associated fn called through an alias of a projection of its parameter, `Scalar::<C>::from_uint(..)` of `type
// Scalar<C> = <C as Arith>::Scalar;` (elliptic-curve).
trait Arith: Copy {
    type Scalar: FromUint<Uint = u32> + Copy + Show;
}
trait FromUint {
    type Uint;
    fn from_uint(u: Self::Uint) -> Self;
    const TWO: u8 = 2;
}
trait Show {
    fn show(&self) -> u32;
}
#[derive(Clone, Copy)]
struct Curve;
#[derive(Clone, Copy)]
struct S(u32);
impl FromUint for S {
    type Uint = u32;
    fn from_uint(u: u32) -> S {
        S(u + 1)
    }
}
impl Show for S {
    fn show(&self) -> u32 {
        self.0
    }
}
impl Arith for Curve {
    type Scalar = S;
}
type Scalar<C> = <C as Arith>::Scalar;
struct Value<C: Arith>(u32, C);
impl<C: Arith> Value<C> {
    fn to_scalar(self) -> Scalar<C> {
        Scalar::<C>::from_uint(self.0)
    }
    fn to_scalar2(self) -> Scalar<C> {
        <Scalar<C>>::from_uint(self.0)
    }
    fn to_scalar3(self) -> Scalar<C> {
        C::Scalar::from_uint(self.0)
    }
    fn k(&self) -> u8 {
        Scalar::<C>::TWO
    }
}
fn main() {
    println!(
        "{} {} {}",
        Value(4, Curve).to_scalar().show(),
        Value(5, Curve).to_scalar2().show(),
        Value(6, Curve).to_scalar3().show()
    );
    println!("{} {}", Scalar::<Curve>::from_uint(8).show(), Value(1, Curve).k());
}
