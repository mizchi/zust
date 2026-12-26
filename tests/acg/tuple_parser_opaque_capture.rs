trait Parser<I, O, E> {
    fn next(&mut self, input: &mut I) -> Result<O, E>;
    fn into_pair(self) -> (Self, Option<O>)
    where
        Self: Sized,
    {
        (self, None)
    }
}
impl<I, O, E, F: FnMut(&mut I) -> Result<O, E>> Parser<I, O, E> for F {
    fn next(&mut self, i: &mut I) -> Result<O, E> {
        self(i)
    }
}
impl<I, O1, O2, E, A: Parser<I, O1, E>, B: Parser<I, O2, E>> Parser<I, (O1, O2), E> for (A, B) {
    fn next(&mut self, i: &mut I) -> Result<(O1, O2), E> {
        Ok((self.0.next(i)?, self.1.next(i)?))
    }
}
fn add(i: &mut u8) -> Result<u16, ()> {
    *i += 1;
    Ok(*i as u16)
}
fn append<I>(mut text: String) -> impl Parser<I, usize, ()> {
    move |_: &mut I| {
        text.push('x');
        Ok(text.len())
    }
}
fn main() {
    let mut i = 2u8;
    let (mut plain, _) = (add, add).into_pair();
    println!("{:?}", plain.next(&mut i));
    let (mut p, _output) = (add, append::<u8>("abc".to_owned())).into_pair();
    println!("{:?}", p.next(&mut i));
    println!("{:?}", p.next(&mut i));
}
