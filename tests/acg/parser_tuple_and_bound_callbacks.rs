trait Parser<I, O, E> {
    fn parse_next(&mut self, i: &mut I) -> Result<O, E>;
    fn map<F: FnMut(O) -> Q, Q>(self, f: F) -> Map<Self, F, I, O, Q, E>
    where
        Self: Sized,
    {
        Map {
            parser: self,
            fun: f,
            phantom: std::marker::PhantomData,
        }
    }
}
struct Map<P, F, I, O, Q, E> {
    parser: P,
    fun: F,
    phantom: std::marker::PhantomData<(I, O, Q, E)>,
}
impl<I, O, Q, E, P: Parser<I, O, E>, F: FnMut(O) -> Q> Parser<I, Q, E> for Map<P, F, I, O, Q, E> {
    fn parse_next(&mut self, i: &mut I) -> Result<Q, E> {
        Ok((self.fun)(self.parser.parse_next(i)?))
    }
}
impl<I, O, E, F: FnMut(&mut I) -> Result<O, E>> Parser<I, O, E> for F {
    fn parse_next(&mut self, i: &mut I) -> Result<O, E> {
        self(i)
    }
}
trait Output: Sized {
    fn basic(ch: u8) -> Self;
    fn dict(k: Self, v: Self) -> Self;
    fn array(v: Self) -> Self;
}
impl Output for u32 {
    fn basic(ch: u8) -> Self {
        ch as u32
    }
    fn dict(k: Self, v: Self) -> Self {
        k * 1000 + v
    }
    fn array(v: Self) -> Self {
        v
    }
}
fn key<T: Output>(i: &mut &[u8]) -> Result<T, ()> {
    let v = i[0];
    *i = &i[1..];
    Ok(T::basic(v))
}
fn single_type<'i, T: Output>(_depth: u8) -> impl Parser<&'i [u8], T, ()> {
    move |i: &mut &'i [u8]| key(i)
}
impl<I, A, B, E, P: Parser<I, A, E>, Q: Parser<I, B, E>> Parser<I, (A, B), E> for (P, Q) {
    fn parse_next(&mut self, i: &mut I) -> Result<(A, B), E> {
        Ok((self.0.parse_next(i)?, self.1.parse_next(i)?))
    }
}

fn pair<'i, T: Output>(depth: u8) -> impl Parser<&'i [u8], T, ()> {
    move |i: &mut &'i [u8]| {
        (key, single_type(depth))
            .map(|(k, v)| T::dict(k, v))
            .parse_next(i)
    }
}
fn array<'i, T: Output>(depth: u8) -> impl Parser<&'i [u8], T, ()> {
    move |i: &mut &'i [u8]| single_type(depth).map(T::array).parse_next(i)
}
fn qualified<'i, T: Output>() -> impl Parser<&'i [u8], T, ()> {
    move |i: &mut &'i [u8]| key.map(<T as Output>::array).parse_next(i)
}
fn main() {
    let mut i: &[u8] = b"abcd";
    println!("{:?}", pair::<u32>(1).parse_next(&mut i));
    println!("{:?}", array::<u32>(1).parse_next(&mut i));
    println!("{:?}", qualified::<u32>().parse_next(&mut i));
}
