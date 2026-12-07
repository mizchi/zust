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
fn main() { println!("{} {}", zero::<f32>(), ConcreteAlias::ZERO.0); }
