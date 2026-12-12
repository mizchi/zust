trait Parser<I, O, E> {
    fn step(&mut self, input: I) -> Result<O, E>;
}

trait Input {}

impl Input for u16 {}

impl<I: Input, O, E, F: FnMut(I) -> Result<O, E>> Parser<I, O, E> for F {
    fn step(&mut self, input: I) -> Result<O, E> {
        self(input)
    }
}

trait Choice<I, O, E> {
    fn choose(&mut self, input: I) -> Result<O, E>;
}

impl<I: Copy, O, E, A: Parser<I, O, E>, B: Parser<I, O, E>> Choice<I, O, E> for (A, B) {
    fn choose(&mut self, input: I) -> Result<O, E> {
        match self.0.step(input) {
            ok @ Ok(_) => ok,
            Err(_) => self.1.step(input),
        }
    }
}

fn wrap<I: Input, O, E, P: Choice<I, O, E>>(mut parsers: P) -> impl Parser<I, O, E> {
    move |input: I| parsers.choose(input)
}

fn main() {
    let first = |input: u16| -> Result<usize, u8> { if input == 1 { Ok(7) } else { Err(3) } };
    let offset = &8usize;
    let second = move |input: u16| -> Result<usize, u8> { Ok(input as usize + *offset) };
    let mut parser = wrap((first, second));
    println!("{} {}", parser.step(1u16).unwrap(), parser.step(2u16).unwrap());
}
