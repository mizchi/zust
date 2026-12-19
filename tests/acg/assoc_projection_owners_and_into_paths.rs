// Associated types reached through a supertrait's binding, a blanket impl's default method, a closure's Output in
// a field, impls of one type beside a blanket impl of its trait, and `Into::into` paths whose result an `impl Into<U>`
// argument decides (rustc 1.97 accepts each and prints the same)
use std::fmt::Display;

mod supertrait_binding {
    pub trait Base { type Out; fn get(&self) -> Self::Out; }
    pub trait Sub: Base { fn twice(&self) -> u8 { 2 } }
    pub struct S<T>(pub T);
    impl<T: Copy> Base for S<T> { type Out = T; fn get(&self) -> T { self.0 } }
    impl<T: Copy> Sub for S<T> {}
    pub fn by_bound<X: Sub<Out = u16>>(x: X) -> u16 { x.get() }
    pub fn run() {
        // (`dyn Sub<Out = i64>` binds Base's Out, and the literal is an i64)
        let b: Box<dyn Sub<Out = i64>> = Box::new(S(5));
        println!("{} {} {}", b.get(), b.twice(), by_bound(S(7)));
        // (`Item = isize` binds Iterator's Item, so the vector's literals are isizes)
        let v = vec![1, 2, 3, 4, 5, 6];
        println!("{}", pairwise_sub(Box::new(v.into_iter())));
    }
    fn pairwise_sub(mut t: Box<dyn DoubleEndedIterator<Item = isize>>) -> isize {
        let mut result = 0;
        loop {
            match (t.next(), t.next_back()) {
                (Some(f), Some(b)) => result += b - f,
                _ => return result,
            }
        }
    }
}

mod blanket_defaults {
    pub trait DigitSum: Sized {
        fn digits(self) -> Self;
        fn digit_sum(self) -> u32 { 1 }
    }
    impl<I> DigitSum for I where I: Iterator<Item = u8> {
        fn digits(self) -> I { self }
    }
    pub fn run() {
        // (the literals are u8s, the Item the blanket impl's where clause asks of the receiver)
        let xs = vec![1, 2, 3];
        println!("{}", xs.into_iter().digits().digit_sum());
    }
}

mod closure_output_fields {
    pub struct A<F: FnOnce() -> T, T>(pub F::Output);
    pub fn once<T, F: FnOnce() -> T>(f: F) -> Option<A<F, T>> { Some(A(f())) }
    pub struct B<F: Fn(u8) -> T, T>(pub F::Output, pub F);
    pub fn keep<T, F: Fn(u8) -> T>(f: F) -> B<F, T> { let v = f(3); B(v, f) }
    pub fn run() {
        match once(|| 4) {
            Some(A(4)) => print!("four "),
            _ => print!("other "),
        }
        let b = keep(|x| x as u32 * 2);
        println!("{} {}", b.0, (b.1)(5));
    }
}

mod own_impl_beside_blanket {
    pub trait AsQuery { type Query; }
    pub struct Table;
    pub struct Query;
    impl AsQuery for Table { type Query = Query; }
    pub trait FilterDsl<P> { type Output; fn filter(self, p: P) -> Self::Output; }
    // (for any T whose query filters, beside the query's own impl, which the blanket cannot cover: Query is no
    // AsQuery)
    impl<T: AsQuery, P> FilterDsl<P> for T where T::Query: FilterDsl<P> {
        type Output = <T::Query as FilterDsl<P>>::Output;
        fn filter(self, _p: P) -> Self::Output { unreachable!() }
    }
    impl<P> FilterDsl<P> for Query { type Output = &'static str; fn filter(self, _p: P) -> &'static str { "query" } }
    pub type Filter<S, P> = <S as FilterDsl<P>>::Output;
    pub trait HandleDelete { type Filter; }
    impl<T: AsQuery> HandleDelete for T where T::Query: FilterDsl<()> { type Filter = Filter<T::Query, ()>; }
    pub struct Pair;
    pub trait Conv<P> { type Out; fn conv(&self, p: P) -> Self::Out; }
    pub trait Marker {}
    impl<T: Marker, P> Conv<P> for T { type Out = (); fn conv(&self, _p: P) {} }
    impl Conv<u8> for Pair { type Out = u16; fn conv(&self, p: u8) -> u16 { p as u16 * 2 } }
    impl Conv<bool> for Pair { type Out = &'static str; fn conv(&self, p: bool) -> &'static str { if p { "y" } else { "n" } } }
    pub fn run() {
        let a: <Query as FilterDsl<u8>>::Output = Query.filter(1u8);
        let b: <Table as HandleDelete>::Filter = "table";
        let c: <Pair as Conv<u8>>::Out = Pair.conv(4);
        let d: <Pair as Conv<bool>>::Out = Pair.conv(true);
        println!("{a} {b} {c} {d}");
    }
}

mod into_paths {
    use super::Display;
    trait Trait { type Assoc; }
    impl Trait for () { type Assoc = (); }
    fn unit() -> impl Into<<() as Trait>::Assoc> {}
    fn small() -> impl Into<u16> { 5u8 }
    fn text() -> impl Into<String> { "ab" }
    fn show<T: Display>(t: T) -> String { format!("{t}") }
    pub fn run() {
        // (as statements, the result is the U of the argument's `impl Into<U>`)
        Into::into(unit());
        Into::into(small());
        Into::into(text());
        let a: u16 = Into::into(small());
        let s: String = std::convert::Into::into(text());
        // (and by std's path with the target written)
        let b = std::convert::Into::<u16>::into(small());
        let c = core::convert::Into::<u32>::into(6u8);
        let d = <u8 as std::convert::Into<u64>>::into(7u8);
        println!("{a} {s} {b} {c} {d} {}", show(Into::<u64>::into(8u8)));
    }
}

fn main() {
    supertrait_binding::run();
    blanket_defaults::run();
    closure_output_fields::run();
    own_impl_beside_blanket::run();
    into_paths::run();
}
