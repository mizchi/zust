use std::str::Chars;

#[derive(Clone)]
struct Input<'a> {
    chars: Chars<'a>,
}

fn advance(input: &mut Input<'_>) -> Option<char> {
    input.chars.next()
}

impl Input<'_> {
    fn first(&self) -> Option<char> {
        advance(&mut self.clone())
    }
}

fn main() {
    let mut input = Input { chars: "éclair".chars() };
    println!("{:?} {:?}", input.first(), input.first());
    println!("{:?}", advance(&mut input));
    println!("{:?} {:?}", input.first(), advance(&mut input));
}
