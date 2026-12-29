// The parameters of an impl's fn called without them, from an iterator whose `Item` the bound writes with `Self`:
// `WnafBase::multiscalar_mul(iter::once((self, rhs)))` (wnaf).
use std::iter;
use std::marker::PhantomData;
use std::ops::Mul;
trait Group: Copy {
    type Scalar: Copy + Num;
    fn show(&self) -> u32;
    fn make(x: u32) -> Self;
}
trait Num {
    fn num(&self) -> u32;
}
trait Window {
    const N: u32;
}
struct Scalar<F, W>(F, PhantomData<W>);
struct Base<G, W>(G, PhantomData<W>);
impl<G: Group, W: Window> Base<G, W> {
    fn multi<'a, I>(pairs: I) -> G
    where
        I: Clone + Iterator<Item = (&'a Self, &'a Scalar<G::Scalar, W>)>,
        G: 'a,
        W: 'a,
    {
        G::make(pairs.map(|(b, s)| b.0.show() * s.0.num() + W::N).sum())
    }
    fn first<I: Iterator<Item = Self>>(mut it: I) -> u32 {
        it.next().unwrap().0.show() + W::N
    }
    fn sum<I: IntoIterator<Item = Self>>(it: I) -> u32 {
        it.into_iter().map(|b| b.0.show() + W::N).sum()
    }
}
impl<G: Group, W: Window> Mul<&Scalar<G::Scalar, W>> for &Base<G, W> {
    type Output = G;
    fn mul(self, rhs: &Scalar<G::Scalar, W>) -> G {
        Base::multi(iter::once((self, rhs)))
    }
}
#[derive(Clone, Copy, Debug)]
struct P(u32);
impl Num for u8 {
    fn num(&self) -> u32 {
        *self as u32
    }
}
impl Group for P {
    type Scalar = u8;
    fn show(&self) -> u32 {
        self.0
    }
    fn make(x: u32) -> P {
        P(x)
    }
}
struct W5;
struct W6;
impl Window for W5 {
    const N: u32 = 5;
}
impl Window for W6 {
    const N: u32 = 6;
}
fn main() {
    println!(
        "{:?} {:?}",
        &Base::<P, W5>(P(3), PhantomData) * &Scalar(7, PhantomData),
        &Base::<P, W6>(P(3), PhantomData) * &Scalar(7, PhantomData)
    );
    let b = Base::<P, W6>(P(3), PhantomData);
    println!("{}", Base::first(vec![b].into_iter()));
    println!(
        "{}",
        Base::sum(vec![Base::<P, W5>(P(3), PhantomData), Base(P(4), PhantomData)])
    );
}
