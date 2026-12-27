use std::marker::PhantomData;
trait Parse<I, O, E> {
    fn parse_next(&mut self, i: &mut I) -> Result<O, E>;
}
impl<I, O, E, F: FnMut(&mut I) -> Result<O, E>> Parse<I, O, E> for F {
    fn parse_next(&mut self, i: &mut I) -> Result<O, E> {
        self(i)
    }
}
impl<E> Parse<&str, char, E> for char {
    fn parse_next(&mut self, _: &mut &str) -> Result<char, E> {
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

trait Accumulate<T> {}
impl<T> Accumulate<T> for () {}
impl<T> Accumulate<T> for Vec<T> {}
struct Repeat<P, I, O, C, E> {
    p: P,
    d: PhantomData<(I, O, C, E)>,
}
fn repeat<Input, Output, Accumulator, Error, F>(
    p: F,
) -> Repeat<F, Input, Output, Accumulator, Error>
where
    F: Parse<Input, Output, Error>,
    Accumulator: Accumulate<Output>,
{
    Repeat { p, d: PhantomData }
}
impl<P: Parse<I, O, E>, I, O, E> Repeat<P, I, O, (), E> {
    fn fold<Init, Op, R>(mut self, mut init: Init, mut op: Op) -> impl Parse<I, R, E>
    where
        Init: FnMut() -> R,
        Op: FnMut(R, O) -> R,
    {
        move |input: &mut I| Ok(op(init(), self.p.parse_next(input)?))
    }
}
fn single(_: &mut &str) -> Result<char, ()> {
    Ok('a')
}
fn multi<'a>(i: &mut &'a str) -> Result<Vec<char>, ()> {
    repeat(choose((single, 'x')))
        .fold(Vec::new, |mut acc, item| {
            acc.push(item);
            acc
        })
        .parse_next(i)
}
fn single_char<'a>(i: &mut &'a str) -> Result<Vec<char>, ()> {
    repeat('p')
        .fold(Vec::new, |mut acc, item| {
            acc.push(item);
            acc
        })
        .parse_next(i)
}
fn main() {
    println!("{:?} {:?}", multi(&mut "first"), single_char(&mut "second"));
}
