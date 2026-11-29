// A str method's pattern that is a function of a char but no closure literal: a generic fn's `P: FnMut(char) -> bool`
// (proc-macro2's `Cursor::starts_with_fn`), a closure in a variable, a fn. The `_fn` helpers, as for a closure
struct Cursor<'a> {
    rest: &'a str,
}

impl<'a> Cursor<'a> {
    fn starts_with_fn<P>(&self, f: P) -> bool
    where
        P: FnMut(char) -> bool,
    {
        self.rest.starts_with(f)
    }

    fn skip_while<P: FnMut(char) -> bool>(&self, f: P) -> &'a str {
        self.rest.trim_start_matches(f)
    }
}

fn is_x(c: char) -> bool {
    c == 'x'
}

fn main() {
    let c = Cursor { rest: "x1 y" };
    println!("{} {} {:?}", c.starts_with_fn(|ch| ch.is_ascii_digit()), c.starts_with_fn(is_x), c.skip_while(is_x));
    let digit = |ch: char| ch.is_ascii_digit();
    let s = String::from("42abc");
    println!("{} {} {}", "1a".starts_with(digit), s.starts_with(digit), "ab1".ends_with(digit));
    println!("{} {:?} {:?}", "xyz".starts_with(is_x), "a1b2".find(digit), "ab12".trim_end_matches(digit));
    println!("{:?}", "a1b2".split(digit).collect::<Vec<_>>());
    let mut seen = 0;
    let counted = "abc".starts_with(|ch: char| {
        seen += 1;
        ch == 'a'
    });
    println!("{} {}", counted, seen);
}
