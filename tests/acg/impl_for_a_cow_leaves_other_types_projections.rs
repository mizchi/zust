// An impl for `Cow<'static, B>` says nothing of another type's associated types (proptest's Arbitrary).
use std::borrow::{Borrow, Cow};

trait Make: Sized {
    type Params: Default;
    fn make(p: Self::Params) -> Self;
}

impl Make for usize {
    type Params = (u8, u16);
    fn make(p: (u8, u16)) -> usize {
        p.0 as usize + p.1 as usize
    }
}

impl Make for String {
    type Params = u8;
    fn make(p: u8) -> String {
        format!("s{p}")
    }
}

impl<T: Make> Make for Vec<T> {
    type Params = (bool, T::Params);
    fn make(p: (bool, T::Params)) -> Vec<T> {
        if p.0 {
            vec![T::make(p.1)]
        } else {
            vec![]
        }
    }
}

// (an impl for the Cow of a parameter: B decides which type of the prelude's stands for it)
impl<A: Make + Borrow<B>, B: ToOwned<Owned = A> + ?Sized> Make for Cow<'static, B> {
    type Params = A::Params;
    fn make(p: A::Params) -> Self {
        Cow::Owned(A::make(p))
    }
}

fn make_with<A, P>(p: P) -> A
where
    P: Default,
    A: Make<Params = P>,
{
    A::make(p)
}

fn main() {
    let a: usize = make_with((3, Default::default()));
    let b: String = make_with(Default::default());
    let c: Vec<usize> = make_with((true, (Default::default(), 9)));
    println!("{a} {b} {c:?}");
}
