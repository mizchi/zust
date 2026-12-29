trait Scale {
    const LEVEL: usize;
    const LIMIT: i32;
    const FACTOR: i32;
    type Next: Scale;
}
const fn fits<P: Scale, const END: i32>() -> bool {
    END <= P::LIMIT
}
const fn scaled<P: Scale, const END: i32>(n: i32) -> i32 {
    if fits::<P, END>() {
        debug_assert!(n <= END);
        n * P::FACTOR
    } else {
        assert!(P::LEVEL < P::Next::LEVEL);
        scaled::<P::Next, END>(n)
    }
}
const END: i32 = 1;
const fn select<const END: i32>(n: i32) -> i32 {
    enum Low {}
    impl Scale for Low {
        const LEVEL: usize = 0;
        const LIMIT: i32 = 2;
        const FACTOR: i32 = 3;
        type Next = High;
    }
    enum High {}
    impl Scale for High {
        const LEVEL: usize = 1;
        const LIMIT: i32 = 8;
        const FACTOR: i32 = 5;
        type Next = Self;
    }
    scaled::<Low, END>(n)
}
const V: i32 = select::<5>(4);
const SMALL: i32 = select::<2>(1);
fn value<const A: i32>() -> i32 {
    A
}
// A type parameter does not shadow a constant in the value namespace.
const fn outer<END>() -> i32 {
    END
}
const ORIGINAL: i32 = outer::<[(); 2]>();
fn main() {
    println!(
        "{} {} {} {}",
        value::<V>(),
        value::<SMALL>(),
        END,
        value::<ORIGINAL>()
    );
}
