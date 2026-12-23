// A fn item as the receiver of a trait method that a blanket impl gives callables, nom's `u8.map(|x| x as i8).parse(i)`:
// the trait's default method with Self the item's fn type, its arguments from the impl's signature, and a generic
// item's type arguments from what follows the call.

pub type IResult<I, O, E = ()> = Result<(I, O), E>;

pub trait Parser<I, O, E> {
    fn parse(&mut self, input: I) -> IResult<I, O, E>;

    fn map<G, O2>(self, g: G) -> Map<Self, G, O>
    where
        G: FnMut(O) -> O2,
        Self: Sized,
    {
        Map { f: self, g, _o: std::marker::PhantomData }
    }
}

impl<'a, I, O, E, F> Parser<I, O, E> for F
where
    F: FnMut(I) -> IResult<I, O, E> + 'a,
{
    fn parse(&mut self, i: I) -> IResult<I, O, E> {
        self(i)
    }
}

pub struct Map<F, G, O1> {
    f: F,
    g: G,
    _o: std::marker::PhantomData<O1>,
}

impl<'a, I, O1, O2, E, F: Parser<I, O1, E>, G: FnMut(O1) -> O2> Parser<I, O2, E> for Map<F, G, O1> {
    fn parse(&mut self, i: I) -> IResult<I, O2, E> {
        match self.f.parse(i) {
            Err(e) => Err(e),
            Ok((i, o)) => Ok((i, (self.g)(o))),
        }
    }
}

pub trait ParseError<I> {
    fn eof(input: I) -> Self;
}

#[derive(Debug)]
pub struct Eof;

impl<I> ParseError<I> for Eof {
    fn eof(_: I) -> Self {
        Eof
    }
}

pub trait Input: Sized {
    fn first(&self) -> Option<u8>;
    fn rest(self) -> Self;
}

impl<'a> Input for &'a [u8] {
    fn first(&self) -> Option<u8> {
        self.get(0).copied()
    }
    fn rest(self) -> Self {
        &self[1..]
    }
}

// (a generic fn named like the primitive it parses, as nom's)
pub fn u8<I: Input, E: ParseError<I>>(input: I) -> IResult<I, u8, E> {
    match input.first() {
        Some(b) => Ok((input.rest(), b)),
        None => Err(E::eof(input)),
    }
}

pub fn i8<I: Input, E: ParseError<I>>(i: I) -> IResult<I, i8, E> {
    u8.map(|x| x as i8).parse(i)
}

fn byte(input: &[u8]) -> IResult<&[u8], u8> {
    match input.split_first() {
        Some((&b, rest)) => Ok((rest, b)),
        None => Err(()),
    }
}

fn doubled(i: &[u8]) -> IResult<&[u8], u16> {
    byte.map(|x| x as u16 * 2).parse(i)
}

fn through_pointer(i: &[u8]) -> IResult<&[u8], bool> {
    let f: fn(&[u8]) -> IResult<&[u8], u8> = byte;
    f.map(|x| x > 100).parse(i)
}

fn first_of_concrete(i: &[u8]) -> IResult<&[u8], i8, Eof> {
    u8.map(|x| x as i8 - 1).parse(i)
}

fn main() {
    let r: IResult<&[u8], i8, Eof> = i8(&[0xff, 1][..]);
    let s: IResult<&[u8], i8, Eof> = i8(&[][..]);
    println!("{:?} {:?}", r, s);
    println!("{:?} {:?}", doubled(&[200, 7]), doubled(&[]));
    println!("{:?} {:?}", through_pointer(&[101]), through_pointer(&[3, 4]));
    println!("{:?}", first_of_concrete(&[0, 9]));
}
