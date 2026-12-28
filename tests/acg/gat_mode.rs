// A mode trait with a generic associated type, `type Output<T>`, as nom 8's OutputMode has: the type arguments of its
// projections come from the calls' other arguments and from the result

// a generic fn item typed by a later argument
mod later_argument {
    fn mk<T, F: FnOnce() -> T>(f: F, slot: &mut Vec<T>) {
        slot.push(f());
    }
    pub fn main() {
        let mut s: Vec<Vec<u32>> = vec![];
        mk(Vec::new, &mut s);
        println!("{:?}", s);
    }
}

// or by the result
mod by_result {
    fn bind<T, F: FnOnce() -> T>(f: F) -> T {
        f()
    }
    fn mk<T>() -> Vec<T> {
        vec![]
    }
    fn many() -> Vec<u32> {
        bind(mk)
    }
    fn many1() -> Vec<u32> {
        bind(|| mk())
    }
    struct S;
    impl S {
        fn bind<T, F: FnOnce() -> T>(f: F) -> T {
            f()
        }
    }
    fn many2() -> Vec<u32> {
        S::bind(mk)
    }
    pub fn main() {
        println!("{:?} {:?} {:?}", many(), many1(), many2());
    }
}

mod by_trait_result {
    trait Mode {
        fn bind<T, F: FnOnce() -> T>(f: F) -> T;
    }
    struct S;
    impl Mode for S {
        fn bind<T, F: FnOnce() -> T>(f: F) -> T {
            f()
        }
    }
    fn mk<T>() -> Vec<T> {
        vec![]
    }
    fn many<M: Mode>() -> Vec<u32> {
        M::bind(mk)
    }
    pub fn main() {
        println!("{:?}", many::<S>());
    }
}

mod bind_item {
    trait Mode {
        type Output<T>;
        fn bind<T, F: FnOnce() -> T>(f: F) -> Self::Output<T>;
    }
    struct Check;
    impl Mode for Check {
        type Output<T> = ();
        fn bind<T, F: FnOnce() -> T>(_: F) -> Self::Output<T> {}
    }
    fn mk<T>() -> Vec<T> {
        vec![]
    }
    fn many<M: Mode>() -> M::Output<Vec<u32>> {
        M::bind(mk::<u32>)
    }
    fn many1<M: Mode>() -> M::Output<Vec<u32>> {
        M::bind(|| mk())
    }
    pub fn main() {
        println!("{:?} {:?}", many::<Check>(), many1::<Check>());
    }
}

// `M::combine(res, ..,
// mut res, o
//  ..)`
mod combine {
    trait Mode {
        type Output<T>;
        fn bind<T, F: FnOnce() -> T>(f: F) -> Self::Output<T>;
        fn combine<T, U, V, F: FnOnce(T, U) -> V>(x: Self::Output<T>, y: Self::Output<U>, f: F) -> Self::Output<V>;
    }
    struct Check;
    impl Mode for Check {
        type Output<T> = ();
        fn bind<T, F: FnOnce() -> T>(_: F) -> Self::Output<T> {}
        fn combine<T, U, V, F: FnOnce(T, U) -> V>(_: Self::Output<T>, _: Self::Output<U>, _: F) -> Self::Output<V> {}
    }
    fn one<M: Mode>() -> M::Output<u32> {
        M::bind(|| 1)
    }
    fn many<M: Mode>() -> M::Output<Vec<u32>> {
        let res = M::bind(Vec::new);
        res
    }
    fn many3<M: Mode>() -> Result<(u8, M::Output<Vec<u32>>), u8> {
        let mut res = M::bind(Vec::new);
        let mut i = 0;
        loop {
            if i > 3 {
                return Ok((i, res));
            }
            res = M::combine(res, one::<M>(), |mut res, o| {
                res.push(o);
                res
            });
            i += 1;
        }
    }
    fn many2<M: Mode>() -> M::Output<Vec<u32>> {
        let mut res = M::bind(Vec::new);
        res = M::combine(res, one::<M>(), |mut res, o| {
            res.push(o);
            res
        });
        res
    }
    pub fn main() {
        println!("{:?}", many3::<Check>());
        println!("{:?} {:?}", many::<Check>(), many2::<Check>());
    }
}

mod combine_param {
    trait Mode {
        type Output<T>;
        fn bind<T, F: FnOnce() -> T>(f: F) -> Self::Output<T>;
        fn combine<T, U, V, F: FnOnce(T, U) -> V>(x: Self::Output<T>, y: Self::Output<U>, f: F) -> Self::Output<V>;
    }
    struct Check;
    impl Mode for Check {
        type Output<T> = ();
        fn bind<T, F: FnOnce() -> T>(_: F) -> Self::Output<T> {}
        fn combine<T, U, V, F: FnOnce(T, U) -> V>(_: Self::Output<T>, _: Self::Output<U>, _: F) -> Self::Output<V> {}
    }
    fn one<M: Mode>() -> M::Output<u32> {
        M::bind(|| 1)
    }
    fn m<M: Mode>(a: M::Output<u8>) -> M::Output<Vec<u32>> {
        M::combine(a, one::<M>(), |x, o| {
            let mut v = vec![];
            v.push(o + u32::from(x));
            v
        })
    }
    pub fn main() {
        println!("{:?}", m::<Check>(()));
    }
}

mod combine_lets {
    trait Mode {
        type Output<T>;
        fn bind<T, F: FnOnce() -> T>(f: F) -> Self::Output<T>;
        fn combine<T, U, V, F: FnOnce(T, U) -> V>(x: Self::Output<T>, y: Self::Output<U>, f: F) -> Self::Output<V>;
    }
    struct Check;
    impl Mode for Check {
        type Output<T> = ();
        fn bind<T, F: FnOnce() -> T>(_: F) -> Self::Output<T> {}
        fn combine<T, U, V, F: FnOnce(T, U) -> V>(_: Self::Output<T>, _: Self::Output<U>, _: F) -> Self::Output<V> {}
    }
    fn one<M: Mode>() -> M::Output<u32> {
        M::bind(|| 1)
    }
    fn m<M: Mode>() -> M::Output<Vec<u32>> {
        let a = M::bind(|| vec![1u32]);
        let b = M::bind(|| 1u32);
        M::combine(a, b, |mut x, o| {
            x.push(o);
            x
        })
    }
    pub fn main() {
        println!("{:?}", m::<Check>());
    }
}

// a parser over the mode of a mode
mod many {
    trait Mode {
        type Output<T>;
        fn bind<T, F: FnOnce() -> T>(f: F) -> Self::Output<T>;
        fn map<T, U, F: FnOnce(T) -> U>(x: Self::Output<T>, f: F) -> Self::Output<U>;
    }
    struct Emit;
    impl Mode for Emit {
        type Output<T> = T;
        fn bind<T, F: FnOnce() -> T>(f: F) -> Self::Output<T> {
            f()
        }
        fn map<T, U, F: FnOnce(T) -> U>(x: Self::Output<T>, f: F) -> Self::Output<U> {
            f(x)
        }
    }
    struct Check;
    impl Mode for Check {
        type Output<T> = ();
        fn bind<T, F: FnOnce() -> T>(_: F) -> Self::Output<T> {}
        fn map<T, U, F: FnOnce(T) -> U>(_: Self::Output<T>, _: F) -> Self::Output<U> {}
    }
    trait OutputMode {
        type Output: Mode;
    }
    struct OutputM<M>(M);
    impl<M: Mode> OutputMode for OutputM<M> {
        type Output = M;
    }
    trait P<I> {
        type Out;
        fn go<OM: OutputMode>(&mut self, i: I) -> Result<(I, <OM::Output as Mode>::Output<Self::Out>), u8>;
    }
    struct One;
    impl P<char> for One {
        type Out = char;
        fn go<OM: OutputMode>(&mut self, i: char) -> Result<(char, <OM::Output as Mode>::Output<Self::Out>), u8> {
            Ok((i, OM::Output::bind(|| i)))
        }
    }
    struct Many<F>(F);
    impl<I, F: P<I>> P<I> for Many<F> {
        type Out = Vec<<F as P<I>>::Out>;
        fn go<OM: OutputMode>(&mut self, i: I) -> Result<(I, <OM::Output as Mode>::Output<Self::Out>), u8> {
            let mut acc = OM::Output::bind(Vec::new);
            match self.0.go::<OutputM<OM::Output>>(i) {
                Err(e) => Err(e),
                Ok((i, o)) => {
                    acc = OM::Output::map(o, |o| {
                        let mut v = Vec::with_capacity(4);
                        v.push(o);
                        v
                    });
                    Ok((i, acc))
                }
            }
        }
    }
    pub fn main() {
        println!(
            "{:?} {:?}",
            Many(One).go::<OutputM<Emit>>('a'),
            Many(One).go::<OutputM<Check>>('b')
        );
    }
}

mod optional {
    trait Mode {
        type Output<T>;
        fn bind<T, F: FnOnce() -> T>(f: F) -> Self::Output<T>;
        fn map<T, U, F: FnOnce(T) -> U>(x: Self::Output<T>, f: F) -> Self::Output<U>;
    }
    struct Emit;
    impl Mode for Emit {
        type Output<T> = T;
        fn bind<T, F: FnOnce() -> T>(f: F) -> Self::Output<T> {
            f()
        }
        fn map<T, U, F: FnOnce(T) -> U>(x: Self::Output<T>, f: F) -> Self::Output<U> {
            f(x)
        }
    }
    struct Check;
    impl Mode for Check {
        type Output<T> = ();
        fn bind<T, F: FnOnce() -> T>(_: F) -> Self::Output<T> {}
        fn map<T, U, F: FnOnce(T) -> U>(_: Self::Output<T>, _: F) -> Self::Output<U> {}
    }
    trait OutputMode {
        type Output: Mode;
    }
    struct OutputM<M>(M);
    impl<M: Mode> OutputMode for OutputM<M> {
        type Output = M;
    }
    trait P<I> {
        type Out;
        fn go<OM: OutputMode>(&mut self, i: I) -> Result<(I, <OM::Output as Mode>::Output<Self::Out>), u8>;
    }
    struct One;
    impl P<char> for One {
        type Out = char;
        fn go<OM: OutputMode>(&mut self, i: char) -> Result<(char, <OM::Output as Mode>::Output<Self::Out>), u8> {
            Ok((i, OM::Output::bind(|| i)))
        }
    }
    struct Opt<F>(F);
    impl<I: Clone, F: P<I>> P<I> for Opt<F> {
        type Out = Option<<F as P<I>>::Out>;
        fn go<OM: OutputMode>(&mut self, i: I) -> Result<(I, <OM::Output as Mode>::Output<Self::Out>), u8> {
            match self.0.go::<OutputM<OM::Output>>(i.clone()) {
                Err(_) => Ok((i, OM::Output::bind(|| None))),
                Ok((i, o)) => Ok((i, OM::Output::map(o, Some))),
            }
        }
    }
    pub fn main() {
        println!(
            "{:?} {:?}",
            Opt(One).go::<OutputM<Emit>>('a'),
            Opt(One).go::<OutputM<Check>>('b')
        );
    }
}

// the error type of a parser's parser
mod error_type {
    trait New<I>: Sized {
        fn new(i: I) -> Self;
    }
    #[derive(Debug)]
    struct Er<I>(I);
    impl<I> New<I> for Er<I> {
        fn new(i: I) -> Self {
            Er(i)
        }
    }
    trait Ps<I> {
        type Error: New<I>;
        fn go(&self, i: I) -> Option<Self::Error>;
    }
    struct One;
    impl<'a> Ps<&'a str> for One {
        type Error = Er<&'a str>;
        fn go(&self, i: &'a str) -> Option<Er<&'a str>> {
            Some(Er(i))
        }
    }
    struct Pre<F, G> {
        f: F,
        g: G,
    }
    impl<I: Clone, E: New<I>, F: Ps<I, Error = E>, G: Ps<I, Error = E>> Ps<I> for Pre<F, G> {
        type Error = E;
        fn go(&self, i: I) -> Option<E> {
            self.f.go(i.clone());
            self.g.go(i)
        }
    }
    struct Mp<F>(F);
    impl<I: Clone, F: Ps<I>> Ps<I> for Mp<F> {
        type Error = <F as Ps<I>>::Error;
        fn go(&self, i: I) -> Option<Self::Error> {
            let mk = || <F as Ps<I>>::Error::new(i.clone());
            let e = mk();
            let _ = self.0.go(i.clone());
            Some(e)
        }
    }
    pub fn main() {
        println!("{:?}", Mp(One).go("a"));
        println!("{:?}", Mp(Pre { f: One, g: One }).go("b"));
    }
}

fn main() {
    later_argument::main();
    by_result::main();
    by_trait_result::main();
    bind_item::main();
    combine::main();
    combine_param::main();
    combine_lets::main();
    many::main();
    optional::main();
    error_type::main();
}
