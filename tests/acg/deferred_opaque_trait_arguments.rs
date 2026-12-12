trait Input {
    type Output;
    fn output(self, offset: usize) -> Self::Output;
}

impl Input for u16 {
    type Output = usize;
    fn output(self, offset: usize) -> usize {
        self as usize + offset
    }
}

trait Parser<I, O, E> {
    fn step(&mut self, input: I) -> Result<O, E>;
}

impl<I, O, E, F: FnMut(I) -> Result<O, E>> Parser<I, O, E> for F {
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

fn wrap<I, O, E, P: Choice<I, O, E>>(mut parsers: P) -> impl Parser<I, O, E> {
    move |input: I| parsers.choose(input)
}

fn literal<I: Input, E>(token: usize) -> impl Parser<I, I::Output, E> {
    move |input: I| Ok(input.output(token))
}

fn main() {
    let mut direct = literal::<_, u8>(3);
    let direct_result = direct.step(5u16).unwrap();

    let first = literal::<_, u8>(2);
    let second = literal::<_, u8>(8);
    let mut parser = wrap((first, second));
    println!("{} {}", direct_result, parser.step(5u16).unwrap());
}
