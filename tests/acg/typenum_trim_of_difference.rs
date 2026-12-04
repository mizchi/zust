// typenum's Trim: `<U as Invert>::Output`, then its trailing zeros, then inverted again
use std::marker::PhantomData;
pub trait Bit { const V: u64; }
pub struct B0;
pub struct B1;
impl Bit for B0 { const V: u64 = 0; }
impl Bit for B1 { const V: u64 = 1; }
pub trait Unsigned { fn to_u64() -> u64; }
pub struct UTerm;
pub struct UInt<U, B>(PhantomData<(U, B)>);
impl Unsigned for UTerm { fn to_u64() -> u64 { 0 } }
impl<U: Unsigned, B: Bit> Unsigned for UInt<U, B> { fn to_u64() -> u64 { U::to_u64() * 2 + B::V } }
pub trait InvertedUnsigned { fn to_u64() -> u64; }
pub struct InvertedUTerm;
pub struct InvertedUInt<IU: InvertedUnsigned, B: Bit>(PhantomData<(IU, B)>);
impl InvertedUnsigned for InvertedUTerm { fn to_u64() -> u64 { 0 } }
impl<IU: InvertedUnsigned, B: Bit> InvertedUnsigned for InvertedUInt<IU, B> { fn to_u64() -> u64 { IU::to_u64() * 2 + B::V } }

pub trait Trim { type Output; }
pub type TrimOut<A> = <A as Trim>::Output;
pub trait TrimTrailingZeros { type Output; }
pub trait Invert { type Output; }
pub trait PrivateInvert<Rhs> { type Output; }
pub type PrivateInvertOut<A, Rhs> = <A as PrivateInvert<Rhs>>::Output;

impl Invert for UTerm { type Output = InvertedUTerm; }
impl<U: Unsigned, B: Bit> Invert for UInt<U, B>
where U: PrivateInvert<InvertedUInt<InvertedUTerm, B>>,
{ type Output = PrivateInvertOut<U, InvertedUInt<InvertedUTerm, B>>; }
impl<IU: InvertedUnsigned> PrivateInvert<IU> for UTerm { type Output = IU; }
impl<IU: InvertedUnsigned, U: Unsigned, B: Bit> PrivateInvert<IU> for UInt<U, B>
where U: PrivateInvert<InvertedUInt<IU, B>>,
{ type Output = PrivateInvertOut<U, InvertedUInt<IU, B>>; }
impl Invert for InvertedUTerm { type Output = UTerm; }
impl<IU: InvertedUnsigned, B: Bit> Invert for InvertedUInt<IU, B>
where IU: PrivateInvert<UInt<UTerm, B>>,
{ type Output = <IU as PrivateInvert<UInt<UTerm, B>>>::Output; }
impl<U: Unsigned> PrivateInvert<U> for InvertedUTerm { type Output = U; }
impl<U: Unsigned, IU: InvertedUnsigned, B: Bit> PrivateInvert<U> for InvertedUInt<IU, B>
where IU: PrivateInvert<UInt<U, B>>,
{ type Output = <IU as PrivateInvert<UInt<U, B>>>::Output; }
impl TrimTrailingZeros for InvertedUTerm { type Output = InvertedUTerm; }
impl<IU: InvertedUnsigned> TrimTrailingZeros for InvertedUInt<IU, B1> { type Output = Self; }
impl<IU: InvertedUnsigned> TrimTrailingZeros for InvertedUInt<IU, B0>
where IU: TrimTrailingZeros,
{ type Output = <IU as TrimTrailingZeros>::Output; }
impl<U: Unsigned> Trim for U
where
    U: Invert,
    <U as Invert>::Output: TrimTrailingZeros,
    <<U as Invert>::Output as TrimTrailingZeros>::Output: Invert,
{ type Output = <<<U as Invert>::Output as TrimTrailingZeros>::Output as Invert>::Output; }

pub trait PrivateSub<Rhs = Self> { type Output; }
pub type PrivateSubOut<A, Rhs> = <A as PrivateSub<Rhs>>::Output;
pub trait Minus<Rhs> { type Output; }
impl Minus<UTerm> for UTerm { type Output = UTerm; }
impl<Ul: Unsigned, Bl: Bit, Ur: Unsigned> Minus<Ur> for UInt<Ul, Bl>
where
    UInt<Ul, Bl>: PrivateSub<Ur>,
    PrivateSubOut<UInt<Ul, Bl>, Ur>: Trim,
{ type Output = TrimOut<PrivateSubOut<UInt<Ul, Bl>, Ur>>; }
impl<U: Unsigned> PrivateSub<UTerm> for U { type Output = U; }
impl<Ul: Unsigned, Ur: Unsigned> PrivateSub<UInt<Ur, B0>> for UInt<Ul, B0>
where Ul: PrivateSub<Ur>,
{ type Output = UInt<PrivateSubOut<Ul, Ur>, B0>; }
impl<Ul: Unsigned, Ur: Unsigned> PrivateSub<UInt<Ur, B0>> for UInt<Ul, B1>
where Ul: PrivateSub<Ur>,
{ type Output = UInt<PrivateSubOut<Ul, Ur>, B1>; }
impl<Ul: Unsigned, Ur: Unsigned> PrivateSub<UInt<Ur, B1>> for UInt<Ul, B1>
where Ul: PrivateSub<Ur>,
{ type Output = UInt<PrivateSubOut<Ul, Ur>, B0>; }

// (of a type parameter: nothing is known of `Ul`'s Invert but that it has one)
fn trimmed<Ul: Unsigned + Trim>() -> u64
where TrimOut<Ul>: Unsigned,
{ <TrimOut<Ul> as Unsigned>::to_u64() }

type U4 = UInt<UInt<UInt<UTerm, B1>, B0>, B0>;
type U6 = UInt<UInt<UInt<UTerm, B1>, B1>, B0>;
// 0b0110, with a zero in front: trimmed, 6
type U6z = UInt<UInt<UInt<UInt<UTerm, B0>, B1>, B1>, B0>;
fn main() {
    println!("{}", <<U4 as Invert>::Output as InvertedUnsigned>::to_u64());
    println!("{}", trimmed::<U4>());
    println!("{}", trimmed::<U6>());
    println!("{}", <U6z as Unsigned>::to_u64());
    println!("{}", trimmed::<U6z>());
    // 6 - 4 = 2, and 6 - 6 = 0 (all its digits trimmed)
    println!("{}", <<U6 as Minus<U4>>::Output as Unsigned>::to_u64());
    println!("{}", <<U6 as Minus<U6>>::Output as Unsigned>::to_u64());
}
