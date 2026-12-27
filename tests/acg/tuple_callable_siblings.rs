// Infer the shared error type from the other branch of an unannotated choice.
use std::marker::PhantomData;

struct Wrap<F, G, I, A, B, E> {
    f: F,
    g: G,
    p: PhantomData<(I, A, B, E)>,
}

trait Parser<I, A, E> {
    fn next(&mut self, i: &mut I) -> Result<A, E>;
    fn parse(&mut self, mut i: I) -> Result<A, E> {
        self.next(&mut i)
    }
    fn map<G, B>(self, g: G) -> Wrap<Self, G, I, A, B, E>
    where
        Self: Sized,
        G: FnMut(A) -> B,
    {
        Wrap {
            f: self,
            g,
            p: PhantomData,
        }
    }
}

impl<I, A, E, F> Parser<I, A, E> for F
where
    F: FnMut(&mut I) -> Result<A, E>,
{
    fn next(&mut self, i: &mut I) -> Result<A, E> {
        self(i)
    }
}

impl<I, A, E, B, F: Parser<I, A, E>, G: FnMut(A) -> B> Parser<I, B, E> for Wrap<F, G, I, A, B, E> {
    fn next(&mut self, i: &mut I) -> Result<B, E> {
        let a = self.f.next(i)?;
        Ok((self.g)(a))
    }
}

trait Stream {
    type Slice;
    fn value(&self) -> Self::Slice;
}

impl Stream for u16 {
    type Slice = u16;
    fn value(&self) -> u16 {
        *self
    }
}

fn eof<I: Stream + Copy, E>(i: &mut I) -> Result<I::Slice, E> {
    Ok(i.value())
}

trait Alt<I, O, E> {
    fn choice(&mut self, i: &mut I) -> Result<O, E>;
}

impl<I, O, E, A: Parser<I, O, E>, B: Parser<I, O, E>> Alt<I, O, E> for (A, B) {
    fn choice(&mut self, i: &mut I) -> Result<O, E> {
        self.0.next(i).or_else(|_| self.1.next(i))
    }
}

fn alt<I, O, E, T: Alt<I, O, E>>(mut alternatives: T) -> impl Parser<I, O, E> {
    move |i: &mut I| alternatives.choice(i)
}

fn many(i: &mut u16) -> Result<usize, bool> {
    Ok(*i as usize)
}

fn main() {
    let first = eof.map(|_| 4usize);
    let result = alt((first, |s: &mut _| many(s))).parse(3u16);
    println!("{}", result.unwrap());
    let second = eof.map(|n| n as usize + 1);
    let result = alt((second, many)).parse(7u16);
    println!("{}", result.unwrap());
}
