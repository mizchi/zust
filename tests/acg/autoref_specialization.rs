// Autoref specialization: traits with one method name, for a type under fewer and fewer references. rustc takes the first
// whose bounds hold, with their arguments (`T: From<Raw>`), and goes on to the next where they do not
#![allow(dead_code)]

mod value_parser {
    #[derive(Clone)]
    pub struct Raw(#[allow(dead_code)] Vec<u8>);
    use std::str::FromStr;
    pub struct Pick<T>(std::marker::PhantomData<T>);
    impl<T> Pick<T> { pub fn new() -> Self { Pick(std::marker::PhantomData) } }
    pub trait ViaRaw { fn pick(&self) -> &'static str; }
    impl<T> ViaRaw for &&&&Pick<T> where T: From<Raw> + Clone + Send + Sync + 'static {
        fn pick(&self) -> &'static str { "From<Raw>" }
    }
    pub trait ViaRawRef { fn pick(&self) -> &'static str; }
    impl<T> ViaRawRef for &&&Pick<T> where T: for<'s> From<&'s Raw> + Clone {
        fn pick(&self) -> &'static str { "From<&Raw>" }
    }
    pub trait ViaString { fn pick(&self) -> &'static str; }
    impl<T> ViaString for &&Pick<T> where T: From<String> + Clone {
        fn pick(&self) -> &'static str { "From<String>" }
    }
    pub trait ViaStr { fn pick(&self) -> &'static str; }
    impl<T> ViaStr for &Pick<T> where T: for<'s> From<&'s str> + Clone {
        fn pick(&self) -> &'static str { "From<&str>" }
    }
    pub trait ViaFromStr { fn pick(&self) -> &'static str; }
    impl<T> ViaFromStr for Pick<T> where T: FromStr + Clone {
        fn pick(&self) -> &'static str { "FromStr" }
    }
    #[derive(Clone)]
    struct P;
    impl From<&Raw> for P { fn from(_: &Raw) -> P { P } }
    #[derive(Clone)]
    struct A;
    impl From<String> for A { fn from(_: String) -> A { A } }
    #[derive(Clone)]
    struct B;
    impl From<&str> for B { fn from(_: &str) -> B { B } }

    pub fn run() {
        println!("{}", (&&&&&Pick::<f64>::new()).pick());
        println!("{}", (&&&&&Pick::<String>::new()).pick());
        println!("{}", (&&&&&Pick::<P>::new()).pick());
        println!("{}", (&&&&&Pick::<Raw>::new()).pick());
        println!("{}", (&&&&&Pick::<A>::new()).pick());
        println!("{}", (&&&&&Pick::<B>::new()).pick());
        println!("{}", (&&&&&Pick::<u8>::new()).pick());
        println!("{}", (&&&&Pick::<Raw>::new()).pick());
        println!("{}", Pick::<i64>::new().pick());
        println!("{}", (&Pick::<bool>::new()).pick());
        println!("{}", (&&&&&Pick::<std::rc::Rc<str>>::new()).pick());
    }
}

mod shown {
    use std::fmt::{Debug, Display};
    struct Wrap<T>(T);
    trait ByDisplay { fn show(&self) -> String { "display default".into() } }
    impl<T: Display> ByDisplay for &&Wrap<T> {}
    trait ByDebug { fn show(&self) -> String; }
    impl<T: Debug> ByDebug for &Wrap<T> { fn show(&self) -> String { format!("debug {:?}", self.0) } }
    trait ByName { fn show(&self) -> String; }
    impl<T> ByName for Wrap<T> { fn show(&self) -> String { format!("name {}", std::any::type_name::<T>().rsplit("::").next().unwrap()) } }
    trait Conv<X> { fn conv(self) -> X; }
    struct M; struct N;
    impl Conv<u8> for M { fn conv(self) -> u8 { 1 } }
    impl Conv<u16> for M { fn conv(self) -> u16 { 2 } }
    impl Conv<u16> for N { fn conv(self) -> u16 { 3 } }
    #[derive(Debug)] struct D;
    struct Neither;
    trait A8 { fn k(&self) -> u32; }
    impl<T: Conv<u8>> A8 for &Wrap<T> { fn k(&self) -> u32 { 8 } }
    trait A16 { fn k(&self) -> u32; }
    impl<T: Conv<u16>> A16 for Wrap<T> { fn k(&self) -> u32 { 16 } }
    trait It8 { fn it(&self) -> &'static str; }
    impl<T: Iterator<Item = u8>> It8 for &Wrap<T> { fn it(&self) -> &'static str { "u8 items" } }
    trait ItAny { fn it(&self) -> &'static str; }
    impl<T: Iterator> ItAny for Wrap<T> { fn it(&self) -> &'static str { "items" } }

    pub fn run() {
        println!("{} | {} | {}", (&&&Wrap(3)).show(), (&&&Wrap(D)).show(), (&&&Wrap(Neither)).show());
        println!("{} | {}", (&&Wrap("a")).show(), (&Wrap("a")).show());
        println!("{} {}", (&&Wrap(M)).k(), (&&Wrap(N)).k());
        println!("{} {}", (&&Wrap(vec![1u8].into_iter())).it(), (&&Wrap(vec![1u16].into_iter())).it());
        let x: u8 = M.conv(); let y: u16 = M.conv();
        println!("{x} {y} {}", N.conv());
    }
}

// (nom's `char`: a method of `impl AsCh for &char` on what a closure holds gives a value that borrows nothing of it)
mod parser {
    pub trait AsCh { fn as_ch(self) -> char; fn width(self) -> usize; }
    impl AsCh for char { fn as_ch(self) -> char { self } fn width(self) -> usize { self.len_utf8() } }
    impl<'a> AsCh for &'a char { fn as_ch(self) -> char { *self } fn width(self) -> usize { self.len_utf8() } }
    pub trait Items { type Item; fn first(&self) -> Option<Self::Item>; fn cut(&self, n: usize) -> Self; }
    impl<'a> Items for &'a str { type Item = char; fn first(&self) -> Option<char> { self.chars().next() } fn cut(&self, n: usize) -> Self { &self[n..] } }
    pub fn ch<I: Items>(c: char) -> impl Fn(I) -> Result<(I, char), I> where <I as Items>::Item: AsCh {
        move |i: I| match (i).first().map(|t| { let b = t.as_ch() == c; (&c, b) }) {
            Some((c, true)) => Ok((i.cut(c.width()), c.as_ch())),
            _ => Err(i),
        }
    }

    pub fn run() {
        println!("{:?} {:?}", ch('a')("abc"), ch('b')("abc"));
    }
}

fn main() {
    value_parser::run();
    shown::run();
    parser::run();
}
