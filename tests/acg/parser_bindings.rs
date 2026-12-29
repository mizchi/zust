// Results of `impl Trait` and associated types that only a parameter's bounds, or the use of the result, decide

// a call of a call that returns `impl Parser<I, Output = O, Error = E>`
mod three {
    pub trait Parser<I> {
        type Output;
        type Error;
        fn parse(&mut self, input: I) -> Result<(I, Self::Output), Self::Error>;
    }
    impl<I, O, E, F: FnMut(I) -> Result<(I, O), E>> Parser<I> for F {
        type Output = O;
        type Error = E;
        fn parse(&mut self, i: I) -> Result<(I, O), E> {
            self(i)
        }
    }
    struct Pre<F, G>(F, G);
    impl<I, E, F: Parser<I, Error = E>, G: Parser<I, Error = E>> Parser<I> for Pre<F, G> {
        type Output = <G as Parser<I>>::Output;
        type Error = E;
        fn parse(&mut self, i: I) -> Result<(I, Self::Output), E> {
            let (i, _) = self.0.parse(i)?;
            self.1.parse(i)
        }
    }
    fn pre<I, O, E, F, G>(f: F, g: G) -> impl Parser<I, Output = O, Error = E>
    where
        F: Parser<I, Error = E>,
        G: Parser<I, Output = O, Error = E>,
    {
        Pre(f, g)
    }
    fn dg(i: &str) -> Result<(&str, u8), String> {
        let n = i.bytes().next().ok_or("end".to_string())?;
        Ok((&i[1..], n - b'0'))
    }
    fn an<T: Copy, E>(i: T) -> Result<(T, u8), E> {
        Ok((i, 7))
    }
    fn tag<T: Copy, E>(n: u8) -> impl Fn(T) -> Result<(T, u8), E> {
        move |i| Ok((i, n))
    }
    fn three<I, O, E, F, G, H>(f: F, g: G, h: H) -> impl Parser<I, Output = O, Error = E>
    where
        F: Parser<I, Error = E>,
        G: Parser<I, Error = E>,
        H: Parser<I, Output = O, Error = E>,
    {
        pre(f, pre(g, h))
    }
    pub fn main() {
        println!(
            "{:?} {:?}",
            three(dg, dg, dg).parse("123"),
            three(dg, dg, dg).parse("1")
        );
    }
}

// a generic fn item beside a parameter of the caller's
mod two {
    pub trait Parser<I> {
        type Output;
        type Error;
        fn parse(&mut self, input: I) -> Result<(I, Self::Output), Self::Error>;
    }
    impl<I, O, E, F: FnMut(I) -> Result<(I, O), E>> Parser<I> for F {
        type Output = O;
        type Error = E;
        fn parse(&mut self, i: I) -> Result<(I, O), E> {
            self(i)
        }
    }
    struct Pre<F, G>(F, G);
    impl<I, E, F: Parser<I, Error = E>, G: Parser<I, Error = E>> Parser<I> for Pre<F, G> {
        type Output = <G as Parser<I>>::Output;
        type Error = E;
        fn parse(&mut self, i: I) -> Result<(I, Self::Output), E> {
            let (i, _) = self.0.parse(i)?;
            self.1.parse(i)
        }
    }
    fn pre<I, O, E, F, G>(f: F, g: G) -> impl Parser<I, Output = O, Error = E>
    where
        F: Parser<I, Error = E>,
        G: Parser<I, Output = O, Error = E>,
    {
        Pre(f, g)
    }
    fn dg(i: &str) -> Result<(&str, u8), String> {
        let n = i.bytes().next().ok_or("end".to_string())?;
        Ok((&i[1..], n - b'0'))
    }
    fn an<T: Copy, E>(i: T) -> Result<(T, u8), E> {
        Ok((i, 7))
    }
    fn tag<T: Copy, E>(n: u8) -> impl Fn(T) -> Result<(T, u8), E> {
        move |i| Ok((i, n))
    }
    fn two<I, O, E, F>(f: F) -> impl Parser<I, Output = O, Error = E>
    where
        F: Parser<I, Output = O, Error = E>,
        I: Copy,
    {
        pre(an, f)
    }
    fn go(i: &str) -> Result<(&str, u8), String> {
        two(dg).parse(i)
    }
    pub fn main() {
        println!("{:?}", go("123"));
    }
}

// a generic fn item in a struct's literal, called through the struct's method
mod plain {
    pub trait Parser<I> {
        type Output;
        type Error;
        fn parse(&mut self, input: I) -> Result<(I, Self::Output), Self::Error>;
    }
    impl<I, O, E, F: FnMut(I) -> Result<(I, O), E>> Parser<I> for F {
        type Output = O;
        type Error = E;
        fn parse(&mut self, i: I) -> Result<(I, O), E> {
            self(i)
        }
    }
    struct Pre<F, G>(F, G);
    impl<I, E, F: Parser<I, Error = E>, G: Parser<I, Error = E>> Parser<I> for Pre<F, G> {
        type Output = <G as Parser<I>>::Output;
        type Error = E;
        fn parse(&mut self, i: I) -> Result<(I, Self::Output), E> {
            let (i, _) = self.0.parse(i)?;
            self.1.parse(i)
        }
    }
    fn pre<I, O, E, F, G>(f: F, g: G) -> impl Parser<I, Output = O, Error = E>
    where
        F: Parser<I, Error = E>,
        G: Parser<I, Output = O, Error = E>,
    {
        Pre(f, g)
    }
    fn dg(i: &str) -> Result<(&str, u8), String> {
        let n = i.bytes().next().ok_or("end".to_string())?;
        Ok((&i[1..], n - b'0'))
    }
    fn an<T: Copy, E>(i: T) -> Result<(T, u8), E> {
        Ok((i, 7))
    }
    fn tag<T: Copy, E>(n: u8) -> impl Fn(T) -> Result<(T, u8), E> {
        move |i| Ok((i, n))
    }
    fn dn(i: i64) -> Result<(i64, u8), String> {
        Ok((i / 10, (i % 10) as u8))
    }
    fn go<F: Parser<i64, Output = u8, Error = String>>(f: F) -> Result<(i64, u8), String> {
        let mut p = Pre(an, f);
        p.parse(57)
    }
    pub fn main() {
        println!("{:?}", go(dn));
    }
}

// a const parameter of `impl Into<Bc<M>>`
mod generic_item {
    #[derive(Debug, Clone, Copy)]
    struct Bc<const M: u32> {
        b: u32,
    }
    #[derive(Debug)]
    struct Ck<const M: u32, T> {
        c: Bc<M>,
        v: T,
    }
    impl<const M: u32, T> Ck<M, T> {
        fn new(c: impl Into<Bc<M>>, v: T) -> Self {
            Ck { c: c.into(), v }
        }
    }
    fn show<const M: u32, T: Copy + Into<u64>>(c: Ck<M, T>) -> u64 {
        c.c.b as u64 * 100 + c.v.into() * 10 + M as u64
    }
    fn go<const B: u32>(c: Bc<B>, v: u8) -> u64 {
        show(Ck::new(c, v))
    }
    pub fn main() {
        println!("{}", go(Bc::<4> { b: 3 }, 2));
    }
}

// and of `impl TryInto` of a type that both an argument and the result name
mod try_into {
    #[derive(Debug, Clone, Copy)]
    struct Bc<const M: u32> {
        b: u32,
    }
    #[derive(Debug, Clone, Copy)]
    struct Sc<const M: u32> {
        b: Bc<M>,
        u: u32,
    }
    impl<const M: u32> TryFrom<u32> for Bc<M> {
        type Error = String;
        fn try_from(b: u32) -> Result<Self, String> {
            if b <= M { Ok(Bc { b }) } else { Err(format!("{b}>{M}")) }
        }
    }
    impl<const M: u32> TryFrom<Bc<M>> for Sc<M> {
        type Error = ();
        fn try_from(b: Bc<M>) -> Result<Self, ()> {
            if b.b > 0 { Ok(Sc { b, u: b.b - 1 }) } else { Err(()) }
        }
    }
    impl<const M: u32> TryFrom<u32> for Sc<M> {
        type Error = ();
        fn try_from(b: u32) -> Result<Self, ()> {
            Bc::<M>::try_from(b).map_err(|_| ()).and_then(|b| b.try_into())
        }
    }
    #[derive(Debug)]
    struct Ck<C, T> {
        c: C,
        v: T,
    }
    impl<const M: u32, T> Ck<Sc<M>, T> {
        fn new(c: impl TryInto<Sc<M>>, v: T) -> Result<Self, String> {
            Ok(Ck {
                c: c.try_into().map_err(|_| "no".to_string())?,
                v,
            })
        }
    }
    fn show<const M: u32, T: Copy + Into<u64>>(c: Ck<Sc<M>, T>) -> u64 {
        (c.c.b.b * 10 + c.c.u) as u64 * 100 + c.v.into() * 10 + M as u64
    }
    fn go<const B: u32>(c: impl TryInto<Sc<B>>, v: u8) -> Result<u64, String> {
        Ok(show(Ck::new(c.try_into().map_err(|_| "signed".to_string())?, v)?))
    }
    pub fn main() {
        println!("{:?} {:?}", go(Bc::<4> { b: 3 }, 2), go::<6>(5u32, 1));
        println!("{:?}", go(Bc::<4> { b: 0 }, 2));
    }
}

// a type parameter of `impl Into<Sc<T>>`
mod into_generic {
    #[derive(Debug, Clone, Copy)]
    struct Bc<T> {
        b: T,
    }
    #[derive(Debug, Clone, Copy)]
    struct Sc<T> {
        b: T,
        u: u32,
    }
    impl<T> From<Bc<T>> for Sc<T> {
        fn from(b: Bc<T>) -> Self {
            Sc { b: b.b, u: 1 }
        }
    }
    fn go<T: std::fmt::Debug>(c: impl Into<Sc<T>>) -> String {
        let c = c.into();
        format!("{:?} {}", c.b, c.u)
    }
    pub fn main() {
        println!("{:?} {:?}", go(Bc { b: 3 }), go(Sc { b: "a", u: 9 }));
    }
}

// a generic fn item that a method's argument types
mod item_receiver {
    pub trait Parser<I> {
        fn parse(&mut self, input: I) -> u8;
    }
    impl<I, F: FnMut(I) -> u8> Parser<I> for F {
        fn parse(&mut self, i: I) -> u8 {
            self(i)
        }
    }
    fn id<T>(_i: T) -> u8 {
        1
    }
    fn go<I, F: Parser<I>>(f: F) -> impl Parser<I> {
        f
    }
    pub fn main() {
        let r = go(id).parse(5i64);
        println!("{:?}", r);
    }
}

mod wrapped {
    pub trait Parser<I> {
        type Output;
        type Error;
        fn parse(&mut self, input: I) -> Result<Self::Output, Self::Error>;
    }
    impl<I, O, E, F: FnMut(I) -> Result<O, E>> Parser<I> for F {
        type Output = O;
        type Error = E;
        fn parse(&mut self, i: I) -> Result<O, E> {
            self(i)
        }
    }
    fn id<T, E>(i: T) -> Result<T, E> {
        Ok(i)
    }
    fn go<I, O, E, F>(f: F) -> impl Parser<I, Output = O, Error = E>
    where
        F: Parser<I, Output = O, Error = E>,
    {
        W(f)
    }
    fn h(i: i64) -> Result<i64, String> {
        go(id).parse(i)
    }
    pub fn main() {
        println!("{:?}", h(5));
    }
    struct W<F>(F);
    impl<I, F: Parser<I>> Parser<I> for W<F> {
        type Output = F::Output;
        type Error = F::Error;
        fn parse(&mut self, i: I) -> Result<F::Output, F::Error> {
            self.0.parse(i)
        }
    }
}

// rayon's `unzip` into `(Vec<_>, Vec<_>)` over `F::Output`
mod unzip {
    trait PExt<T> {
        fn pext(&mut self, t: T);
    }
    impl<T: Send> PExt<T> for Vec<T> {
        fn pext(&mut self, t: T) {
            self.push(t)
        }
    }
    impl<'a, T: Copy + Send + Sync + 'a> PExt<&'a T> for Vec<T> {
        fn pext(&mut self, t: &'a T) {
            self.push(*t)
        }
    }
    trait PI: Sized {
        type Item;
        fn all(self) -> Vec<Self::Item>;
        fn mp<F: Fn(Self::Item) -> R, R: Send>(self, f: F) -> Mp<Self, F> {
            Mp(self, f)
        }
        fn unz<A: Send, B: Send, FromA, FromB>(self) -> (FromA, FromB)
        where
            Self: PI<Item = (A, B)>,
            FromA: Default + Send + PExt<A>,
            FromB: Default + Send + PExt<B>,
        {
            let mut a = FromA::default();
            let mut b = FromB::default();
            for (x, y) in self.all() {
                a.pext(x);
                b.pext(y);
            }
            (a, b)
        }
    }
    struct It<T>(Vec<T>);
    impl<T> PI for It<T> {
        type Item = T;
        fn all(self) -> Vec<T> {
            self.0
        }
    }
    struct Mp<I, F>(I, F);
    impl<I: PI, F: Fn(I::Item) -> R, R: Send> PI for Mp<I, F> {
        type Item = F::Output;
        fn all(self) -> Vec<R> {
            let f = self.1;
            self.0.all().into_iter().map(|x| f(x)).collect()
        }
    }
    #[derive(Debug, Default)]
    struct St {
        n: usize,
    }
    impl std::ops::AddAssign<&St> for St {
        fn add_assign(&mut self, o: &St) {
            self.n += o.n;
        }
    }
    fn enc<T: Copy>(_: T, n: &mut usize) -> (Vec<u8>, St) {
        (vec![1; *n], St { n: *n })
    }
    fn go<T: Copy>(ts: Vec<T>) -> usize {
        let mut cd = vec![1usize, 2];
        let (raw, stats): (Vec<_>, Vec<_>) = It(ts.into_iter().zip(cd.iter_mut()).collect::<Vec<_>>())
            .mp(|(t, c)| enc(t, c))
            .unz();
        let mut all = St::default();
        for s in stats {
            all += &s;
        }
        all.n + raw.len()
    }
    pub fn main() {
        println!("{}", go(vec!['a', 'b']));
    }
}

mod tuple_item {
    trait PI: Sized {
        type Item;
        fn all(self) -> Vec<Self::Item>;
        fn un<A: Default>(self) -> A
        where
            Self: PI<Item = (A,)>,
        {
            self.all().into_iter().next().unwrap().0
        }
    }
    struct It<T>(Vec<T>);
    impl<T> PI for It<T> {
        type Item = T;
        fn all(self) -> Vec<T> {
            self.0
        }
    }
    struct Mp<I, F>(I, F);
    impl<I: PI, F: Fn(I::Item) -> R, R: Send> PI for Mp<I, F> {
        type Item = F::Output;
        fn all(self) -> Vec<R> {
            let f = self.1;
            self.0.all().into_iter().map(|x| f(x)).collect()
        }
    }
    pub fn main() {
        println!("{}", Mp(It(vec![2u8]), |x| (x as u16,)).un());
    }
}

// a parameter of an impl that only the trait's argument gives, in a provided method
mod only_trait_argument {
    trait Folder<Item>: Sized {
        fn consume(self, item: Item) -> Self;
        fn full(&self) -> bool;
        fn eat<I: IntoIterator<Item = Item>>(mut self, iter: I) -> Self {
            for item in iter {
                self = self.consume(item);
                if self.full() {
                    break;
                }
            }
            self
        }
    }
    trait Op<T> {
        type Left;
        fn go<F: Folder<Self::Left>>(&self, item: T, left: F) -> F;
    }
    struct Same;
    impl<A> Op<(A,)> for Same {
        type Left = A;
        fn go<F: Folder<A>>(&self, item: (A,), left: F) -> F {
            left.consume(item.0)
        }
    }
    struct Max(Vec<u8>, usize);
    impl Folder<u8> for Max {
        fn consume(mut self, item: u8) -> Self {
            self.0.push(item);
            self
        }
        fn full(&self) -> bool {
            self.0.len() >= self.1
        }
    }
    struct Un<'b, O, F> {
        op: &'b O,
        left: F,
    }
    impl<'b, T, O: Op<T>, F: Folder<O::Left>> Folder<T> for Un<'b, O, F> {
        fn consume(self, item: T) -> Self {
            Un {
                op: self.op,
                left: self.op.go(item, self.left),
            }
        }
        fn full(&self) -> bool {
            self.left.full()
        }
    }
    pub fn main() {
        let u = Un {
            op: &Same,
            left: Max(vec![], 2),
        };
        println!("{:?}", u.eat(vec![(1u8,), (2,), (3,)]).left.0);
    }
}

fn main() {
    three::main();
    two::main();
    plain::main();
    generic_item::main();
    try_into::main();
    into_generic::main();
    item_receiver::main();
    wrapped::main();
    unzip::main();
    tuple_item::main();
    only_trait_argument::main();
}
