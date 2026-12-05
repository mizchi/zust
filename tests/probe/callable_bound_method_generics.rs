trait Parser<I, O, E> {
    fn parse_next(&mut self, input: &mut I) -> Result<O, E>;
}

impl<I, O, E, F> Parser<I, O, E> for F
where
    F: FnMut(&mut I) -> Result<O, E>,
{
    fn parse_next(&mut self, input: &mut I) -> Result<O, E> {
        self(input)
    }
}

fn input_length(input: &mut &str) -> Result<usize, ()> {
    Ok(input.len())
}

fn main() {
    let mut input = "value";
    let mut item = input_length;
    assert_eq!(item.parse_next(&mut input), Ok(5));

    let mut pointer: fn(&mut &str) -> Result<usize, ()> = input_length;
    assert_eq!(pointer.parse_next(&mut input), Ok(5));
}
