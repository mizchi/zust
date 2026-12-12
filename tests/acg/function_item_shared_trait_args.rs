trait Parser<I, O, E> {
    fn step(&mut self, input: &mut I) -> Result<O, E>;
}

impl<I, O, E, F: FnMut(&mut I) -> Result<O, E>> Parser<I, O, E> for F {
    fn step(&mut self, input: &mut I) -> Result<O, E> {
        self(input)
    }
}

struct First;

impl Parser<u16, usize, u8> for First {
    fn step(&mut self, input: &mut u16) -> Result<usize, u8> {
        Ok(*input as usize)
    }
}

fn tail<I, E>(_: &mut I) -> Result<usize, E> {
    Ok(core::mem::size_of::<I>() + core::mem::size_of::<E>() - 1)
}

fn run<I, E, A, B>(mut parsers: (A, B), mut input: I) -> usize
where
    A: Parser<I, usize, E>,
    B: Parser<I, usize, E>,
{
    parsers.0.step(&mut input).ok().unwrap() + parsers.1.step(&mut input).ok().unwrap()
}

fn main() {
    println!("{}", run((First, tail), 5u16));
}
