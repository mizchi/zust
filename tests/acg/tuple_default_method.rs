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
struct Len(usize);
impl From<std::ops::RangeFrom<usize>> for Len {
    fn from(r: std::ops::RangeFrom<usize>) -> Self {
        Len(r.start)
    }
}
impl From<usize> for Len {
    fn from(n: usize) -> Self {
        Len(n)
    }
}
trait Contains<T> {}
impl<T, F: Fn(T) -> bool> Contains<T> for F {}
fn scan<Set, Input: Stream, Error>(
    range: impl Into<Len>,
    set: Set,
) -> impl Parse<Input, Input::Slice, Error>
where
    Set: Contains<Input::Token>,
{
    let n = range.into().0;
    move |i: &mut Input| {
        let _ = &set;
        let _ = n;
        Ok((*i).slice())
    }
}
fn line<'a>(i: &mut &'a str) -> Result<&'a str, ()> {
    ("//", scan(0.., |c| c != '\n')).take().parse_next(i)
}
fn main() {
    let mut input = "first";
    println!("{}", line(&mut input).unwrap());
    let mut second = "second";
    let text: Result<&str, ()> = ("a", "b").take().parse_next(&mut second);
    println!("{}", text.unwrap());
    let mut third = "third";
    let text: Result<&str, ()> = ("a", scan::<_, &str, ()>(1.., |c| c != '\n'))
        .take()
        .parse_next(&mut third);
    println!("{}", text.unwrap());
}
