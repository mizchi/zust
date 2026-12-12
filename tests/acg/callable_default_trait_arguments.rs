trait Parser<I, O, E> {
    fn step(&mut self, input: I) -> Result<O, E>;

    fn accepts(&mut self, input: I) -> bool {
        self.step(input).is_ok()
    }
}

impl<I, O, E, F: FnMut(I) -> Result<O, E>> Parser<I, O, E> for F {
    fn step(&mut self, input: I) -> Result<O, E> {
        self(input)
    }
}

fn main() {
    let mut parser = |input: u16| -> Result<usize, u8> {
        if input == 0 { Err(3) } else { Ok(input as usize) }
    };
    println!("{} {}", parser.accepts(7u16), parser.accepts(0u16));
}
