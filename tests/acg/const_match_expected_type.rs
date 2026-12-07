use std::marker::PhantomData;

struct Pair<S, D> {
    value: usize,
    types: PhantomData<(S, D)>,
}

impl<S, D> Pair<S, D> {
    const fn compute(a: usize, b: usize) -> Option<Self> {
        Some(Self { value: a + b, types: PhantomData })
    }
}

struct Holder<S, D>(PhantomData<(S, D)>);

impl<S, D> Holder<S, D> {
    const PAIR: Pair<S, D> = match Pair::compute(2, 7) {
        Some(pair) => pair,
        None => panic!("missing pair"),
    };
}

fn main() {
    println!("{}", Holder::<u8, u16>::PAIR.value);
}
