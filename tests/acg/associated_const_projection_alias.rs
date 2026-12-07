trait Word { const ZERO: Self; }
trait Float { type Bits: Word; }
trait Competing { const ZERO: Self; }
impl Competing for u8 { const ZERO: Self = 99; }
impl Word for u8 { const ZERO: Self = 19; }
impl Float for f32 { type Bits = u8; }
type IntTy<F> = <F as Float>::Bits;
fn zero<F: Float>() -> IntTy<F> { IntTy::<F>::ZERO }
struct ConcreteBits(u8);
impl ConcreteBits { const ZERO: Self = Self(7); }
impl Word for ConcreteBits { const ZERO: Self = Self(19); }
impl Float for f64 { type Bits = ConcreteBits; }
type ConcreteAlias = <f64 as Float>::Bits;
trait Select<A> { const MARK: u8; }
trait FloatWithTag<A>: Sized { type Bits: Select<(Self, A)>; }
impl FloatWithTag<u16> for f32 { type Bits = u8; }

struct Host;
impl Select<(Host, u32)> for u8 { const MARK: u8 = 93; }
impl Select<(f32, u16)> for u8 { const MARK: u8 = 33; }

type TaggedBits<F, A> = <F as FloatWithTag<A>>::Bits;
impl Host {
    fn mark<F: FloatWithTag<u16>, A>() -> u8 { TaggedBits::<F, u16>::MARK }
}

trait LocalWord { const VALUE: u8; }
impl LocalWord for u16 { const VALUE: u8 = 11; }

#[allow(non_snake_case)]
fn value<T: LocalWord>() -> u8 {
    let T = 3;
    T::VALUE + T
}

#[allow(non_snake_case)]
fn main() {
    let ConcreteAlias = 5u8;
    println!("{} {} {} {} {}", zero::<f32>(), ConcreteAlias::ZERO.0, Host::mark::<f32, u32>(), ConcreteAlias, value::<u16>());
}
