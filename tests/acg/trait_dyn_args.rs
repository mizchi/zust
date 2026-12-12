// Values coerced to trait objects whose types come from the object's trait. An integer literal given where a
// `&dyn Bar` is expected takes the type of the one impl of Bar for an integer. A callee's trait object parameter with
// the callee's type parameters in its trait arguments (`&dyn Pair<A, B>`) has them from the object it is given, or,
// for a value coerced at the call, from that value's impl of the trait. A trait's defaults for its parameters fill
// what an impl header or a trait object leaves out, and a const argument of a trait object is its value.

mod literals {
    pub trait Bar { fn noop(&self) -> u32; }
    impl Bar for u8 { fn noop(&self) -> u32 { *self as u32 + 100 } }
    pub trait Clam<A> { fn chowder(&self, y: A) -> String; }
    pub struct Foo<A> { x: A }
    impl<A: std::fmt::Debug> Clam<A> for Foo<A> {
        fn chowder(&self, y: A) -> String { format!("{:?}{:?}", self.x, y) }
    }
    fn mk<A>(b: A) -> Foo<A> { Foo { x: b } }
    fn f<A>(x: Box<dyn Clam<A>>, a: A) -> String { x.chowder(a) }
    fn g(b: &dyn Bar) -> u32 { b.noop() }

    pub fn run() {
        let c: &dyn Bar = &5;
        let r = &6;
        let d: &dyn Bar = r;
        let x = 7;
        let e: &dyn Bar = &x;
        let (p, q): (&dyn Bar, &dyn Bar) = (&8, &9);
        let v: Vec<&dyn Bar> = vec![&10, &11];
        let b: Box<dyn Bar> = Box::new(12);
        println!("literals: {} {} {} {} {} {} {} {} {}", c.noop(), d.noop(), e.noop(), p.noop(), q.noop(),
            v[0].noop() + v[1].noop(), g(&13), b.noop(), std::mem::size_of_val(&x));
        let k: Box<dyn Clam<i64>> = Box::new(mk(42));
        println!("literals: {} {} {}", k.chowder(1 << 40), f(Box::new(mk(3)), 4), f(Box::new(mk(5u8)), 6));
    }
}

mod pairs {
    use std::fmt::Debug;
    pub trait Pair<A, B> { fn go(&self, a: A, b: B) -> String; }
    pub struct P;
    impl<A: Debug, B: Debug> Pair<A, B> for P { fn go(&self, a: A, b: B) -> String { format!("{:?}/{:?}", a, b) } }
    fn g<A, B>(p: &dyn Pair<A, B>, a: A, b: B) -> String { p.go(a, b) }
    fn h<A>(p: Box<dyn Pair<A, A> + Send>, a: A) -> String where A: Clone { p.go(a.clone(), a) }
    fn k<T: Debug + Clone>(p: &dyn Pair<T, u8>, t: T) -> String { g(p, t, 7) }

    pub fn run() {
        let p: &dyn Pair<u8, u64> = &P;
        let q: Box<dyn Pair<i16, i16> + Send> = Box::new(P);
        let r: &dyn Pair<&str, u8> = &P;
        println!("pairs: {} {} {}", g(p, 255, 1 << 40), h(q, -3), k(r, "t"));
    }
}

mod coerced {
    pub trait Foo2<T> { fn get(&self) -> usize; }
    pub struct S<T>(T);
    impl<T> Foo2<T> for S<T> { fn get(&self) -> usize { std::mem::size_of::<T>() } }
    impl Foo2<u16> for bool { fn get(&self) -> usize { 99 } }
    fn a<T>(x: &dyn Foo2<T>) -> usize { x.get() }
    fn a2<T: Copy>(x: &dyn Foo2<T>, t: T) -> usize { x.get() + std::mem::size_of_val(&t) * 100 }
    fn b<T>(x: Box<dyn Foo2<T>>) -> usize { x.get() + std::mem::size_of::<T>() * 10 }
    fn c<T: Copy>(x: Box<dyn Foo2<T> + Send>, t: T) -> usize { x.get() + std::mem::size_of_val(&t) * 100 }

    pub fn run() {
        let s: &dyn Foo2<u32> = &S(1);
        println!("coerced: {} {} {} {}", a(&S(1u8)), a(&true), a(&S(1)), a(s));
        println!("coerced: {} {} {} {}", a2(&S(1), 2u16), a2(&S(1u8), 2), a2(&true, 2), a2(s, 3));
        let t: Box<dyn Foo2<u32>> = Box::new(S(1));
        println!("coerced: {} {} {} {}", b(Box::new(S(1u64))), b(Box::new(true)), b(Box::new(S(1))), b(t));
        println!("coerced: {} {} {}", c(Box::new(S(1)), 2u16), c(Box::new(S(1u64)), 2), c(Box::new(true), 2));
    }
}

mod defaults {
    pub trait Tr<T = u8> { fn f(&self) -> usize { std::mem::size_of::<T>() } }
    impl Tr for u32 {}
    impl Tr<u64> for u64 {}
    pub trait Cn<const N: usize = 5> { fn n(&self) -> usize { N } }
    impl Cn for u32 {}
    impl Cn<7> for u64 {}

    pub fn run() {
        let t: &dyn Tr = &1u32;
        let c: &dyn Cn<7> = &1u64;
        let d: &dyn Cn = &1u32;
        println!("defaults: {} {} {} {} {} {} {}", 1u32.f(), 1u64.f(), t.f(), 1u32.n(), <u32 as Cn>::n(&1), c.n(), d.n());
    }
}

mod consts {
    pub trait Trait<const N: u8 = 12> { fn uwu(&self) -> u8 { N } }
    impl Trait for u32 {}
    impl Trait<12> for u64 { fn uwu(&self) -> u8 { *self as u8 } }
    pub trait Foo<const N: usize> { fn myfun(&self) -> usize; }
    pub struct FooType<const N: usize>;
    impl<const N: usize> Foo<N> for FooType<N> { fn myfun(&self) -> usize { N } }
    fn a<const N: usize>(x: &dyn Foo<N>) -> usize { x.myfun() + N }

    pub fn run() {
        let t: &dyn Trait = &1u32;
        let u: &dyn Trait = &3u64;
        let f: &dyn Foo<3> = &FooType::<3>;
        println!("consts: {} {} {} {} {}", t.uwu(), u.uwu(), f.myfun(), a(&FooType::<4>), a(f));
    }
}

mod review {
    // A whole `[(); 3]` type argument is not a const argument.
    fn call<T: std::fmt::Debug>(f: &dyn Fn(T), x: T) { f(x) }
    // Supertrait arguments from the defaults of a bare `dyn Tr`.
    pub trait Sup<X, Y> { fn get(&self, x: X) -> Y; }
    pub trait Tr<A = u8, B = u64>: Sup<B, A> {}
    pub struct S;
    impl Sup<u64, u8> for S { fn get(&self, x: u64) -> u8 { x as u8 + 1 } }
    impl Sup<u8, u64> for S { fn get(&self, x: u8) -> u64 { x as u64 + 1000 } }
    impl Tr for S {}
    // Const arguments written as hex or in braces.
    pub trait C<const N: usize = 7> { fn n(&self) -> usize { N } }
    impl C<12> for S {}
    impl C for S {}

    // A type parameter bound to `[(); 3]` stays the type in `dyn Foo<T>`.
    pub trait Foo<T> { fn f(&self, t: T) -> usize; }
    impl Foo<[(); 3]> for S { fn f(&self, t: [(); 3]) -> usize { t.len() } }
    impl Foo<u8> for S { fn f(&self, t: u8) -> usize { t as usize + 10 } }
    fn foo<T>(x: &dyn Foo<T>, t: T) -> usize { x.f(t) }

    // A field's `dyn C<N>` of `Holder<12>`, laid out before the functions are read.
    pub struct Holder<const N: usize> { x: &'static dyn C<N> }
    pub struct Outer { h: Holder<12>, g: Holder<7> }
    static S0: S = S;

    pub fn run() {
        call::<[(); 3]>(&|a| println!("review: {:?}", a), [(); 3]);
        let f: &dyn Foo<[(); 3]> = &S;
        println!("review: {} {} {}", foo::<[(); 3]>(&S, [(); 3]), foo(&S, 5u8), foo(f, [(); 3]));
        let d: &dyn Tr = &S;
        let h: &dyn C<0xC> = &S;
        let b: &dyn C<{ 12 }> = &S;
        let e: &dyn C = &S;
        println!("review: {} {} {} {}", d.get(300), h.n(), b.n(), e.n());
        let o = Outer { h: Holder { x: &S0 }, g: Holder { x: &S0 } };
        let r: &dyn C<12> = o.h.x;
        println!("review: {} {}", r.n(), o.g.x.n());
    }
}

fn main() {
    literals::run();
    pairs::run();
    coerced::run();
    defaults::run();
    consts::run();
    review::run();
}
