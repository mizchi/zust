use std::fmt;

trait Arbitrary: Sized + fmt::Debug {
    type Parameters: Default;
    type Strategy: fmt::Debug;
    fn arbitrary_with(args: Self::Parameters) -> Self::Strategy;
}

#[derive(Debug)]
struct Just<T>(T);
#[derive(Debug)]
struct OptS<S>(u8, S);

impl Arbitrary for usize {
    type Parameters = ();
    type Strategy = Just<usize>;
    fn arbitrary_with(_: ()) -> Just<usize> {
        Just(7)
    }
}

#[derive(Debug, Clone, Copy)]
enum Never {}

// (an impl for one instance of Option, before the generic one)
impl Arbitrary for Option<Never> {
    type Parameters = ();
    type Strategy = Just<Self>;
    fn arbitrary_with(_: ()) -> Just<Self> {
        Just(None)
    }
}

impl<A: Arbitrary> Arbitrary for Option<A> {
    type Parameters = (u8, A::Parameters);
    type Strategy = OptS<A::Strategy>;
    fn arbitrary_with(args: Self::Parameters) -> Self::Strategy {
        OptS(args.0, A::arbitrary_with(args.1))
    }
}

fn bound<A: Arbitrary<Parameters = P>, P>(p: P) -> A::Strategy {
    A::arbitrary_with(p)
}

fn plain<A: Arbitrary>(p: A::Parameters) -> A::Strategy {
    A::arbitrary_with(p)
}

fn main() {
    println!("{:?}", bound::<Option<usize>, _>((9, ())));
    println!("{:?}", bound::<Option<Option<usize>>, _>((1, (2, ()))));
    println!("{:?}", bound::<Option<Never>, _>(()));
    println!("{:?}", plain::<Option<usize>>((3, ())));
}
