struct Mode<E>(E);
struct Detail;
struct Bad<I, E>(I, E);
trait Problem<I> {
    type Inner;
    fn inner(self) -> Self::Inner;
}
impl<I, E> Problem<I> for Mode<E> {
    type Inner = E;
    fn inner(self) -> E {
        self.0
    }
}
type Modal<O, E = Detail> = Result<O, Mode<E>>;
trait Parser<I, O, E> {
    fn next(&mut self, input: &mut I) -> Result<O, E>;
    fn parse(&mut self, mut input: I) -> Result<O, Bad<I, <E as Problem<I>>::Inner>>
    where
        E: Problem<I>,
    {
        match self.next(&mut input) {
            Ok(v) => Ok(v),
            Err(e) => Err(Bad(input, e.inner())),
        }
    }
}
impl<I, O, E, F> Parser<I, O, E> for F
where
    F: FnMut(&mut I) -> Result<O, E>,
{
    fn next(&mut self, input: &mut I) -> Result<O, E> {
        self(input)
    }
}
fn selector<'s>(input: &mut &'s str) -> Modal<Vec<&'s str>> {
    if input.is_empty() {
        Err(Mode(Detail))
    } else {
        Ok(vec![*input])
    }
}
fn resolve<'a>(input: &'a str) -> Result<Vec<&'a str>, Bad<&'a str, Detail>> {
    let fs = selector.parse(input)?;
    let mut v = Vec::new();
    for c in fs {
        v.push(c);
    }
    Ok(v)
}
fn main() {
    if let Ok(v) = resolve("test") {
        println!("{}", v[0]);
    }
    println!("{}", resolve("").is_err());
}
