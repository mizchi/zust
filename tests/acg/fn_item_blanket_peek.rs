// A generic fn passed by name where a bound's trait has a blanket impl for `F: FnOnce(X) -> T` (syn's
// `input.peek(Token![#])`): X gives the fn's type arguments, and the impl's associated type T comes from the fn's
// result (`T::Token::peek`)
pub trait Token {
    fn peek(c: u8) -> bool;
    fn display() -> &'static str;
}
pub trait IntoSpans<S> {
    fn into_spans(self) -> S;
}
impl IntoSpans<u32> for u32 {
    fn into_spans(self) -> u32 {
        self
    }
}
pub enum TokenMarker {}
impl<S> IntoSpans<S> for TokenMarker {
    fn into_spans(self) -> S {
        match self {}
    }
}
pub trait Peek {
    type Token: Token;
}
impl<F: Copy + FnOnce(TokenMarker) -> T, T: Token> Peek for F {
    type Token = T;
}
pub struct Pound {
    pub span: u32,
}
#[allow(non_snake_case)]
pub fn Pound<S: IntoSpans<u32>>(span: S) -> Pound {
    Pound { span: span.into_spans() }
}
impl Token for Pound {
    fn peek(c: u8) -> bool {
        c == b'#'
    }
    fn display() -> &'static str {
        "`#`"
    }
}
pub struct Stream {
    pub c: u8,
}
impl Stream {
    pub fn peek<T: Peek>(&self, token: T) -> bool {
        let _ = token;
        T::Token::peek(self.c)
    }
}
#[allow(unused_braces)]
fn main() {
    let s = Stream { c: b'#' };
    let t = Stream { c: b'x' };
    println!("{} {} {} {}", s.peek(Pound), t.peek(Pound), s.peek({ Pound }), Pound(7u32).span);
}
