// An associated type written with a generic alias of a projection, typenum's `U<32>`, in an impl before the ones it
// goes through, beside a blanket impl with an associated type of the same name; its const argument names a constant of
// Self, as wnaf's `type StorageSize = U<{ (Self::NUM_BITS + 1) as usize }>;`
trait Params {
    type Size: Unsigned;
    const NAME: &'static str;
}

struct Written;
struct Computed;

impl Params for Written {
    type Size = U<5>;
    const NAME: &'static str = "written";
}

impl Params for Computed {
    type Size = U<{ (Self::BITS / 8 + 1) as usize }>;
    const NAME: &'static str = "computed";
}

trait Field {
    const BITS: u32;
}

impl Field for Computed {
    const BITS: u32 = 8;
}

type U<const N: usize> = <Const<N> as ToUInt>::Output;

trait ToUInt {
    type Output;
}

trait Same<Rhs = Self> {
    type Output;
}

impl<T> Same<T> for T {
    type Output = T;
}

struct Const<const N: usize>;

impl ToUInt for Const<0> {
    type Output = UTerm;
}

impl ToUInt for Const<2> {
    type Output = UInt<UInt<UTerm, B1>, B0>;
}

impl ToUInt for Const<5> {
    type Output = U5;
}

type U5 = UInt<UInt<UInt<UTerm, B1>, B0>, B1>;

struct UTerm;
struct UInt<U, B>(U, B);
struct B0;
struct B1;

trait Bit {
    const BIT: usize;
}

impl Bit for B0 {
    const BIT: usize = 0;
}

impl Bit for B1 {
    const BIT: usize = 1;
}

trait Unsigned {
    const USIZE: usize;
}

impl Unsigned for UTerm {
    const USIZE: usize = 0;
}

impl<U: Unsigned, B: Bit> Unsigned for UInt<U, B> {
    const USIZE: usize = U::USIZE * 2 + B::BIT;
}

fn show<P: Params>() {
    println!("{} {}", P::NAME, P::Size::USIZE);
}

fn main() {
    show::<Written>();
    show::<Computed>();
    println!(
        "{}",
        <<Written as Params>::Size as Unsigned>::USIZE + <<Computed as Params>::Size as Unsigned>::USIZE
    );
}
