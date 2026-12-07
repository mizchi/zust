trait Convert<A> {
    fn convert(value: A) -> Self;
}
impl Convert<u32> for u64 {
    fn convert(value: u32) -> Self { u64::from(value) + 10 }
}

trait Word: From<bool> + Convert<u32> { type Other; }
impl Word for u64 { type Other = i64; }

trait Float {
    type Bits: Word<Other = i64>;
}
impl Float for f64 { type Bits = u64; }
type Bits<F> = <F as Float>::Bits;

fn convert<F: Float>(value: bool, number: u32) -> (Bits<F>, Bits<F>) {
    (Bits::<F>::from(value), Bits::<F>::convert(number))
}

trait UnboundedFloat {
    type Bits: From<bool>;
    type Source;
}
impl UnboundedFloat for f64 {
    type Bits = u64;
    type Source = u32;
}
fn widen<F: UnboundedFloat>(value: F::Source) -> F::Bits
where F::Bits: From<F::Source>
{
    F::Bits::from(value)
}

fn main() {
    let (boolean, converted) = convert::<f64>(true, 7);
    println!("{} {} {}", boolean, converted, widen::<f64>(21));
}
