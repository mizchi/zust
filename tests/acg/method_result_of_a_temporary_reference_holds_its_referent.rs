// A `&self` method whose result has the referent's lifetime (`fn as_borrowed(&self) -> Borrowed<'i>`), called on a
// reference a call gave (pest's `self.stack.peek().expect("..").as_borrowed_or_rc()`): the result holds what the
// referent holds, not the loan of the stack, so self moves while it is used.
use std::rc::Rc;

#[derive(Clone)]
enum Borrowed<'i> {
    Str(&'i str),
    Owned(Rc<String>),
}

impl<'i> Borrowed<'i> {
    fn as_str<'a: 'i>(&'a self) -> &'a str {
        match self {
            Borrowed::Str(s) => s,
            Borrowed::Owned(s) => s.as_str(),
        }
    }
}

enum SpanOrLiteral<'i> {
    Span(&'i str),
    Literal(Borrowed<'i>),
}

impl<'i> SpanOrLiteral<'i> {
    fn as_borrowed(&self) -> Borrowed<'i> {
        match self {
            Self::Span(s) => Borrowed::Str(s),
            Self::Literal(s) => s.clone(),
        }
    }
}

struct State<'i> {
    stack: Vec<SpanOrLiteral<'i>>,
    pos: usize,
}

impl<'i> State<'i> {
    fn match_string(mut self: Box<Self>, s: &str) -> Box<Self> {
        self.pos += s.len();
        self
    }

    fn stack_peek(self: Box<Self>) -> Box<Self> {
        let string = self.stack.last().expect("empty").as_borrowed();
        self.match_string(string.as_str())
    }
}

struct S<'i> {
    s: &'i str,
}

impl<'i> S<'i> {
    fn pair(&self) -> (&'i str, usize) {
        (self.s, self.s.len())
    }
}

fn last_pair<'i>(v: Vec<S<'i>>) -> (&'i str, usize) {
    let x = v.last().unwrap().pair();
    drop(v);
    x
}

fn main() {
    let lit = SpanOrLiteral::Literal(Borrowed::Owned(Rc::new("xyz".to_string())));
    let st = Box::new(State { stack: vec![SpanOrLiteral::Span("ab"), lit], pos: 0 });
    let st = st.stack_peek();
    let st = Box::new(State { stack: vec![SpanOrLiteral::Span("abcd")], pos: st.pos });
    println!("{} {:?}", st.stack_peek().pos, last_pair(vec![S { s: "a" }, S { s: "bc" }]));
}
