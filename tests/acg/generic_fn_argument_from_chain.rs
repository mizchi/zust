// A generic fn given by its name (`P::parse`), whose type parameters only the type of the whole chain after the call
// tells (`.map(Some)`), as rustc infers them (pyo3's `attr.parse_args_with(Punctuated::parse_terminated).map(Some)`)
#[derive(Debug)]
struct Text(&'static str);
type R<T> = Result<T, String>;
trait Parse: Sized {
    fn parse(s: &Text) -> R<Self>;
}
impl Parse for u8 {
    fn parse(s: &Text) -> R<u8> {
        s.0.parse().map_err(|_| format!("not a u8: {}", s.0))
    }
}
impl Parse for String {
    fn parse(s: &Text) -> R<String> {
        Ok(s.0.to_string())
    }
}
#[derive(Debug)]
struct List<T, P>(Vec<T>, Option<P>);
impl<T, P> List<T, P> {
    fn terminated(s: &Text) -> R<Self>
    where
        T: Parse,
        P: Parse,
    {
        Ok(List(vec![T::parse(s)?], P::parse(s).ok()))
    }
}
trait Parser: Sized {
    type Output;
    fn run(self, s: &Text) -> R<Self::Output>;
}
impl<F, T> Parser for F
where
    F: FnOnce(&Text) -> R<T>,
{
    type Output = T;
    fn run(self, s: &Text) -> R<T> {
        self(s)
    }
}
struct Attr(Text);
impl Attr {
    // (the result as the bound's own parameter, a fn pointer's, and a projection of the argument's type)
    fn bound<X>(&self, f: impl FnOnce(&Text) -> R<X>) -> R<X> {
        f(&self.0)
    }
    fn pointer<X>(&self, f: fn(&Text) -> R<X>) -> R<X> {
        f(&self.0)
    }
    fn parser<F: Parser>(&self, f: F) -> R<F::Output> {
        f.run(&self.0)
    }
}
fn one<X: Parse>(s: &Text) -> R<X> {
    X::parse(s)
}
fn a<T: Parse>(x: &Attr) -> R<Option<List<T, u8>>> {
    x.bound(List::terminated).map(Some)
}
fn b<T: Parse>(x: &Attr) -> R<Option<List<T, String>>> {
    x.pointer(List::terminated).map(|l| Some(l))
}
fn c<T: Parse>(x: &Attr) -> R<Option<List<T, u8>>> {
    x.parser(List::terminated).map(Some)
}
fn d(x: &Attr) -> R<Option<List<u8, String>>> {
    x.parser(List::terminated).map_err(|e| e + "!").map(Some)
}
fn e(x: &Attr) -> Option<Box<u8>> {
    x.parser(one).ok().map(Box::new)
}
fn f(x: &Attr) -> R<(String, usize)> {
    x.parser(one).and_then(|s: String| { let n = s.len(); Ok((s, n)) })
}
fn g(x: &Attr) -> R<Vec<u8>> {
    x.bound(one).map(|n| vec![n])
}
fn main() {
    let (n, w) = (Attr(Text("7")), Attr(Text("word")));
    println!("{:?} {:?}", a::<u8>(&n), a::<String>(&w));
    println!("{:?} {:?}", b::<u8>(&n), b::<u8>(&w));
    println!("{:?} {:?}", c::<String>(&n), c::<u8>(&w));
    println!("{:?} {:?}", d(&n), d(&w));
    println!("{:?} {:?} {:?} {:?} {:?}", e(&n), e(&w), f(&w), g(&n), g(&w));
}
