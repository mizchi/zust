// A projection whose self type is no parameter and whose trait arguments are (typenum's
// `<() as PrivateDiv<N, D, Q, R, I>>::Quotient`, #254): the impl is chosen once the arguments are known, through an
// alias, in an impl's associated type, in a where clause and in a method's return type
use std::fmt::Debug;

#[derive(Debug, Default, Clone, Copy)]
pub struct Z;
#[derive(Debug, Clone, Copy)]
pub struct S<N>(N);

impl<N: Default> Default for S<N> {
    fn default() -> Self {
        S(N::default())
    }
}

pub trait PrivateDiv<N, D> {
    type Quotient: Default + Debug;
}

pub type PrivateDivQuot<N, D> = <() as PrivateDiv<N, D>>::Quotient;

impl<D> PrivateDiv<Z, D> for () {
    type Quotient = Z;
}

impl<N, D> PrivateDiv<S<N>, D> for ()
where
    (): PrivateDiv<N, D>,
{
    type Quotient = S<PrivateDivQuot<N, D>>;
}

pub trait Quot<D> {
    type Output;
    fn quot(self, d: D) -> Self::Output;
}

impl<N, D> Quot<D> for S<N>
where
    (): PrivateDiv<S<N>, D>,
{
    type Output = PrivateDivQuot<S<N>, D>;
    fn quot(self, _: D) -> Self::Output {
        Default::default()
    }
}

fn main() {
    let q: PrivateDivQuot<S<S<Z>>, u8> = Default::default();
    println!("{:?}", q);
    println!("{:?}", S(Z).quot(1u8));
    let r: S<S<S<Z>>> = S(S(S(Z))).quot(Z);
    println!("{:?}", r);
}
