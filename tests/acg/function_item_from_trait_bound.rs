trait Parser<I> {
    fn step(&mut self, input: I) -> usize;
}

impl<I: Copy, A: Parser<I>, B: Parser<I>> Parser<I> for (A, B) {
    fn step(&mut self, input: I) -> usize {
        self.0.step(input) + self.1.step(input)
    }
}

impl<F: FnMut(I) -> usize, I> Parser<I> for F {
    fn step(&mut self, input: I) -> usize {
        self(input)
    }
}

struct First;

impl Parser<u16> for First {
    fn step(&mut self, input: u16) -> usize {
        input as usize
    }
}

fn input_width<I>(_: I) -> usize {
    core::mem::size_of::<I>()
}

fn main() {
    println!("{}", (First, input_width).step(5u16));
}
