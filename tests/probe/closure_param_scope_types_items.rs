// A closure's (or fn's) parameter named as an import under another name is not seen where no local is (#347's
// review): in a nested closure's parameter types and result type (`|x: &N, y: (N, u8)|`, `|x| -> Option<N>`), nor in an
// item of the body (`fn inner(x: N)`, `struct W(N);`, `impl`, `type`, `const`, `static`, `use`); in the body's
// expressions it is the parameter
#![allow(non_snake_case, unused_variables, dead_code)]
use std::num::NonZeroU8 as N;

fn of_param(N: u8) -> u8 {
    let h = |x: N| x.get();
    h(std::num::NonZeroU8::new(1).unwrap()) + N
}

fn main() {
    let one = || std::num::NonZeroU8::new(1).unwrap();
    let g1 = |N: u8| {
        let h: fn(N) -> u8 = |x: N| x.get();
        h(one()) + N
    };
    println!("{}", g1(4));
    let g2 = |N: u8| {
        let h = |x: &N, y: (N, u8)| x.get() + y.1;
        h(&one(), (one(), 2)) + N
    };
    println!("{}", g2(4));
    let g3 = |N: u8| {
        let h = move |x: Option<N>| x.map_or(0, |v| v.get());
        h(None) + 7 + N
    };
    println!("{}", g3(4));
    let g4 = |N: u8| {
        let h = |x: u8| -> Option<N> { std::num::NonZeroU8::new(x) };
        h(3).unwrap().get() + N
    };
    println!("{}", g4(4));
    let g5 = |N: u8| {
        fn inner(x: N) -> u8 {
            x.get()
        }
        struct W(N);
        enum E {
            A(N),
        }
        impl E {
            fn get(&self) -> u8 {
                match self {
                    E::A(n) => n.get(),
                }
            }
        }
        trait T {
            fn t(x: N) -> u8;
        }
        type A = Option<N>;
        const K: u8 = 2;
        static S: Option<N> = None;
        use std::num::NonZeroU8 as M;
        let a: A = Some(one());
        let w = W(one());
        inner(one()) + w.0.get() + E::A(one()).get() + a.map_or(0, |v| v.get()) + K + S.map_or(0, |v| v.get()) + M::new(1).unwrap().get() + N
    };
    println!("{}", g5(4));
    let g6 = |N: u8| {
        let h: fn(N) -> u8 = |x: N| x.get();
        let v = Vec::<Option<N>>::new();
        let w: Option<Vec<N>> = None;
        let k: u8 = if N > 1 { N } else { 0 };
        h(std::num::NonZeroU8::new(N).unwrap()) + v.len() as u8 + w.map_or(0, |x| x.len() as u8) + k
    };
    println!("{}", g6(4));
    println!("{}", of_param(4));
}
