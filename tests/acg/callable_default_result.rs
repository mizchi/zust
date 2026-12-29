use std::marker::PhantomData;
trait Stream: Copy {
    type Slice;
    fn slice(self) -> Self::Slice;
}
impl<'a> Stream for &'a str {
    type Slice = &'a str;
    fn slice(self) -> &'a str {
        self
    }
}
trait Parse<I, O, E> {
    fn parse_next(&mut self, i: &mut I) -> Result<O, E>;
    fn take(self) -> Take<Self, I, O, E>
    where
        Self: Sized,
        I: Stream,
    {
        Take {
            p: self,
            d: PhantomData,
        }
    }
}
impl<I, O, E, F: FnMut(&mut I) -> Result<O, E>> Parse<I, O, E> for F {
    fn parse_next(&mut self, i: &mut I) -> Result<O, E> {
        self(i)
    }
}
struct Take<P, I, O, E> {
    p: P,
    d: PhantomData<(I, O, E)>,
}
impl<P: Parse<I, O, E>, I: Stream, O, E> Parse<I, I::Slice, E> for Take<P, I, O, E> {
    fn parse_next(&mut self, i: &mut I) -> Result<I::Slice, E> {
        self.p.parse_next(i)?;
        Ok((*i).slice())
    }
}
struct Repeat<P, I, O, C, E> {
    p: P,
    d: PhantomData<(I, O, C, E)>,
}
fn repeat<I, O, C, E, P: Parse<I, O, E>>(p: P) -> Repeat<P, I, O, C, E> {
    Repeat { p, d: PhantomData }
}
impl<P: Parse<I, O, E>, I: Stream, O, E> Repeat<P, I, O, (), E> {
    fn fold<Init, Op, R>(mut self, mut init: Init, mut op: Op) -> impl Parse<I, R, E>
    where
        Init: FnMut() -> R,
        Op: FnMut(R, O) -> R,
    {
        move |i: &mut I| Ok(op(init(), self.p.parse_next(i)?))
    }
}
fn recognize<'a, O>(f: impl Parse<&'a str, O, ()>) -> impl Parse<&'a str, &'a str, ()> {
    repeat(f).fold(|| (), |_, _| ()).take()
}
fn capture<'a, O>(f: impl Parse<&'a str, O, ()>) -> impl Parse<&'a str, &'a str, ()> {
    Parse::take(f)
}
fn first(i: &mut &str) -> Result<char, ()> {
    Ok(i.chars().next().unwrap())
}
fn main() {
    let mut input = "hello";
    if let Ok(x) = recognize(first).parse_next(&mut input) {
        println!("{}", x);
    }
    let mut other = "world";
    if let Ok(x) = capture(first).parse_next(&mut other) {
        println!("{}", x);
    }
}
