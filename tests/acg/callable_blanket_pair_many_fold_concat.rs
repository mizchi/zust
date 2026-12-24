// cexpr's `concat_str`: `map(pair(p, many0(complete(p))), |(first, v)| Vec::into_iter(v).fold(first, ..))` of
// nom-like combinators, the closure's tuple parameter the pair's outputs
type IResult<I, O, E> = Result<(I, O), E>;

trait Parser<I, O, E> {
    fn parse(&mut self, input: I) -> IResult<I, O, E>;
}

impl<'a, I, O, E, F> Parser<I, O, E> for F
where
    F: FnMut(I) -> IResult<I, O, E> + 'a,
{
    fn parse(&mut self, i: I) -> IResult<I, O, E> {
        self(i)
    }
}

fn pair<I, O1, O2, E, F, G>(mut first: F, mut second: G) -> impl FnMut(I) -> IResult<I, (O1, O2), E>
where
    F: Parser<I, O1, E>,
    G: Parser<I, O2, E>,
{
    move |input: I| {
        let (input, o1) = first.parse(input)?;
        second.parse(input).map(|(i, o2)| (i, (o1, o2)))
    }
}

fn many0<I: Clone, O, E, F>(mut f: F) -> impl FnMut(I) -> IResult<I, Vec<O>, E>
where
    F: Parser<I, O, E>,
{
    move |mut i: I| {
        let mut acc = Vec::new();
        loop {
            match f.parse(i.clone()) {
                Err(_) => return Ok((i, acc)),
                Ok((i1, o)) => {
                    i = i1;
                    acc.push(o);
                }
            }
        }
    }
}

fn complete<I: Clone, O, E, F>(mut f: F) -> impl FnMut(I) -> IResult<I, O, E>
where
    F: Parser<I, O, E>,
{
    move |input: I| f.parse(input)
}

fn map<I, O1, O2, E, F: Parser<I, O1, E>, G: FnMut(O1) -> O2>(mut parser: F, mut f: G) -> impl FnMut(I) -> IResult<I, O2, E> {
    move |input: I| {
        let (input, o1) = parser.parse(input)?;
        Ok((input, f(o1)))
    }
}

#[derive(Copy, Clone)]
struct PRef<'a>(&'a u8);

impl<'a> PRef<'a> {
    fn string(self, input: &'_ [u8]) -> IResult<&'_ [u8], Vec<u8>, u8> {
        match input.split_first() {
            Some((&b, rest)) if b.is_ascii_alphabetic() => Ok((rest, vec![b, *self.0])),
            _ => Err(0),
        }
    }
    fn concat_str(self, input: &'_ [u8]) -> IResult<&'_ [u8], Vec<u8>, u8> {
        map(
            pair(|i| self.string(i), many0(complete(|i| self.string(i)))),
            |(first, v)| {
                Vec::into_iter(v).fold(first, |mut s, elem| {
                    Vec::extend_from_slice(&mut s, Vec::<u8>::as_slice(&elem));
                    s
                })
            },
        )(input)
    }
}

fn main() {
    let base = b'_';
    let r = PRef(&base);
    println!("{:?}", r.concat_str(b"abc1"));
    println!("{:?}", r.concat_str(b"1"));
}
