// An associated const of an impl whose initializer names the type's own const of the name, read by a provided fn of
// the trait, a generic const and a fn: `const ZERO: Self = Self::ZERO;` (primefield's fields).
trait Eq2 {
    fn ct_eq(&self, o: &Self) -> bool;
}
trait Field: Sized + Eq2 {
    const ZERO: Self;
    const ONE: Self;
    fn show(&self) -> u32;
    fn is_zero(&self) -> bool {
        self.ct_eq(&Self::ZERO)
    }
}
trait Zero: Sized {
    fn zero() -> Self;
}
#[derive(Clone, Copy)]
struct U(u32);
impl U {
    pub const ZERO: Self = Self(0);
    pub const ONE: Self = Self(1);
}
#[derive(Clone, Copy)]
struct Scalar(U);
impl Scalar {
    pub const ZERO: Self = Self(U::ZERO);
    pub const ONE: Self = Self(U::ONE);
}
impl Eq2 for Scalar {
    fn ct_eq(&self, o: &Self) -> bool {
        self.0.0 == o.0.0
    }
}
impl Field for Scalar {
    const ZERO: Self = Self::ZERO;
    const ONE: Self = Self::ONE;
    fn show(&self) -> u32 {
        self.0.0
    }
}
struct Aff<F>(F, F);
impl<F: Field> Aff<F> {
    const ID: Self = Self(F::ZERO, F::ONE);
    fn sum(&self) -> u32 {
        self.0.show() + self.1.show()
    }
}
trait Curve {
    type FE: Field;
    const GEN: (Self::FE, Self::FE);
}
struct P;
impl Curve for P {
    type FE = Scalar;
    const GEN: (Scalar, Scalar) = (Scalar::ONE, Scalar::ZERO);
}
fn gen1<C: Curve>() -> u32 {
    C::GEN.0.show() + <C::FE as Field>::ONE.show() + C::FE::ZERO.show()
}
fn f<F: Field>() -> u32 {
    F::ZERO.show() + 10 * F::ONE.show() + F::ZERO.is_zero() as u32
}
fn main() {
    println!(
        "{} {} {}",
        f::<Scalar>(),
        <Scalar as Field>::ONE.show(),
        Scalar::ONE.is_zero()
    );
    println!("{} {}", Aff::<Scalar>::ID.sum(), gen1::<P>());
}
