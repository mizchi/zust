trait AsChar {
    fn is_space(self) -> bool;
}
impl AsChar for u8 {
    fn is_space(self) -> bool {
        self == 32
    }
}
impl AsChar for char {
    fn is_space(self) -> bool {
        self == ' '
    }
}
trait Has<T> {
    fn has(&self, t: T) -> bool;
}
impl<T, F: Fn(T) -> bool> Has<T> for F {
    fn has(&self, t: T) -> bool {
        self(t)
    }
}
impl Has<u8> for u8 {
    fn has(&self, t: u8) -> bool {
        *self == t
    }
}
impl Has<char> for char {
    fn has(&self, t: char) -> bool {
        *self == t
    }
}
impl<T: Copy, F: Has<T>, G: Has<T>> Has<T> for (F, G) {
    fn has(&self, t: T) -> bool {
        self.0.has(t) || self.1.has(t)
    }
}
trait Stream {
    type Token;
    fn first(self) -> Self::Token;
}
impl Stream for &str {
    type Token = char;
    fn first(self) -> char {
        self.chars().next().unwrap()
    }
}
impl Stream for &[u8] {
    type Token = u8;
    fn first(self) -> u8 {
        self[0]
    }
}
trait Parser<I, O> {
    fn next(&mut self, i: &mut I) -> O;
}
impl<I, O, F: FnMut(&mut I) -> O> Parser<I, O> for F {
    fn next(&mut self, i: &mut I) -> O {
        self(i)
    }
}
fn check<S: Has<<I as Stream>::Token>, I: Stream + Copy>(s: S) -> impl Parser<I, bool> {
    move |i: &mut I| s.has((*i).first())
}
trait Branch<I, O> {
    fn run(&mut self, i: &mut I) -> O;
}
impl<I, O, A: Parser<I, O>, B: Parser<I, O>> Branch<I, O> for (A, B) {
    fn run(&mut self, i: &mut I) -> O {
        let _ = self.0.next(i);
        self.1.next(i)
    }
}
fn alt<I, O, A: Branch<I, O>>(mut a: A) -> impl Parser<I, O> {
    move |i: &mut I| a.run(i)
}
fn many<'a, O>(mut p: impl Parser<&'a str, O>) -> impl Parser<&'a str, usize> {
    move |i: &mut &'a str| {
        let _ = p.next(i);
        42
    }
}
fn other(_: &mut &str) -> bool {
    false
}
fn one(input: &mut &str) -> usize {
    many(alt((other, check((AsChar::is_space, 'z'))))).next(input)
}
fn whitespace(input: &mut &str) -> bool {
    check((AsChar::is_space, 'z')).next(input)
}
fn byte(input: &mut &[u8]) -> bool {
    check((AsChar::is_space, b'x')).next(input)
}
fn main() {
    println!("{}", one(&mut " "));
    println!("{} {}", whitespace(&mut " "), whitespace(&mut "x"));
    println!(
        "{} {}",
        byte(&mut b"x".as_slice()),
        byte(&mut b"b".as_slice())
    );
}
