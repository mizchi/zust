use std::marker::PhantomData;

trait Pair {
    type Second;
}

impl<T, U> Pair for (T, U) {
    type Second = U;
}

struct Aligned;
struct Open<T>(PhantomData<T>);

impl<T> Open<T> {
    fn align<A>(self) -> Open<(T, A)> {
        Open(PhantomData)
    }

    fn finish(self) -> u8 where T: Pair<Second = Aligned> {
        17
    }
}

fn main() {
    let initial = Open::<u8>(PhantomData);
    let aligned = initial.align();
    println!("{}", aligned.finish());
}
