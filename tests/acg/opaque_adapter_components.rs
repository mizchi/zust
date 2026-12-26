use std::marker::PhantomData;
trait Stream: Copy {
    type Slice;
    type Token;
    fn slice(self) -> Self::Slice;
}
impl<'a> Stream for &'a str {
    type Slice = &'a str;
    type Token = char;
    fn slice(self) -> &'a str {
        self
    }
}
trait Parse<I, O, E> {
    fn discard(self) -> Discard<Self, I, O, E>
    where
        Self: Sized,
    {
        Discard {
            p: self,
            d: PhantomData,
        }
    }
    fn parse_next(&mut self, i: &mut I) -> Result<O, E>;
}
impl<I, O, E, F: FnMut(&mut I) -> Result<O, E>> Parse<I, O, E> for F {
    fn parse_next(&mut self, i: &mut I) -> Result<O, E> {
        self(i)
    }
}
impl<'a, I: Stream, E> Parse<I, I::Slice, E> for &'a str {
    fn parse_next(&mut self, i: &mut I) -> Result<I::Slice, E> {
        Ok((*i).slice())
    }
}
impl<A: Parse<I, X, E>, B: Parse<I, Y, E>, I, X, Y, E> Parse<I, (X, Y), E> for (A, B) {
    fn parse_next(&mut self, i: &mut I) -> Result<(X, Y), E> {
        Ok((self.0.parse_next(i)?, self.1.parse_next(i)?))
    }
}
struct Discard<F, I, O, E> {
    p: F,
    d: PhantomData<(I, O, E)>,
}
impl<I, O, E, F: Parse<I, O, E>> Parse<I, (), E> for Discard<F, I, O, E> {
    fn parse_next(&mut self, i: &mut I) -> Result<(), E> {
        self.p.parse_next(i)?;
        Ok(())
    }
}
impl<I: Stream, E> Parse<I, char, E> for char {
    fn parse_next(&mut self, _: &mut I) -> Result<char, E> {
        Ok(*self)
    }
}
trait Alt<I, O, E> {
    fn choose(&mut self, i: &mut I) -> Result<O, E>;
}
impl<I, O, E, A: Parse<I, O, E>, B: Parse<I, O, E>> Alt<I, O, E> for (A, B) {
    fn choose(&mut self, i: &mut I) -> Result<O, E> {
        self.0.parse_next(i).or_else(|_| self.1.parse_next(i))
    }
}
fn choose<I, O, E, F: Alt<I, O, E>>(mut t: F) -> impl Parse<I, O, E> {
    move |i: &mut I| t.choose(i)
}
fn hold<'a, O>(mut p: impl Parse<&'a str, O, ()>) -> impl Parse<&'a str, &'a str, ()> {
    move |i: &mut &'a str| {
        p.parse_next(i)?;
        Ok(*i)
    }
}
fn single(_i: &mut &str) -> Result<char, ()> {
    Ok('a')
}
fn scan<I: Stream, E>(c: char) -> impl Parse<I, char, E> {
    move |_: &mut I| Ok(c)
}
fn run<'a>(i: &mut &'a str) -> Result<&'a str, ()> {
    let p = choose((scan('x').discard(), "second".discard()));
    hold(p).parse_next(i)
}
fn parsed<'a>() -> impl Parse<&'a str, &'a str, ()> {
    hold(choose((single.discard(), '/'.discard())))
}
fn main() {
    println!(
        "{} {}",
        run(&mut "first").unwrap(),
        parsed().parse_next(&mut "next").unwrap()
    );
}
