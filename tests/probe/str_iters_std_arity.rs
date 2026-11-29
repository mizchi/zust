// str's iterators named with std's parameters (#266): `Split<'a, P>` with a char, a &str or a function pattern,
// `MatchIndices<'a, &str>`, and those of no type parameter
use std::str::{Bytes, CharIndices, Chars, MatchIndices, Split};

struct Toks<'a> {
    chars: Chars<'a>,
    idx: CharIndices<'a>,
    bytes: Bytes<'a>,
    commas: Split<'a, char>,
}

fn by_str<'a>(s: &'a str) -> Split<'a, &'a str> {
    s.split("::")
}

fn is_sep(c: char) -> bool {
    c == ';' || c == '|'
}

fn by_fn(s: &str) -> Split<'_, fn(char) -> bool> {
    s.split(is_sep as fn(char) -> bool)
}

fn by_pred<P: FnMut(char) -> bool>(s: &str, p: P) -> Split<'_, P> {
    s.split(p)
}

fn hits<'a>(s: &'a str) -> MatchIndices<'a, &'a str> {
    s.match_indices("ab")
}

type Fields<'a> = std::iter::Map<Split<'a, char>, fn(&str) -> usize>;
fn len(s: &str) -> usize {
    s.len()
}
fn lens(s: &str) -> Fields<'_> {
    s.split(',').map(len as fn(&str) -> usize)
}

trait Count {
    fn count_all(self) -> usize;
}
impl<'a> Count for Split<'a, char> {
    fn count_all(self) -> usize {
        self.count()
    }
}

fn main() {
    let s = "a,bc d\nxy";
    let mut t = Toks { chars: s.chars(), idx: s.char_indices(), bytes: s.bytes(), commas: s.split(',') };
    println!("{:?} {:?} {:?} {:?}", t.chars.next(), t.idx.nth(2), t.bytes.next(), t.commas.collect::<Vec<_>>());
    println!("{:?}", by_str("a::b::c").collect::<Vec<_>>());
    println!("{:?}", by_fn("a;b|c").collect::<Vec<_>>());
    println!("{:?}", by_pred("x1y22z", |c| c.is_ascii_digit()).collect::<Vec<_>>());
    println!("{:?}", hits("abcab").collect::<Vec<_>>());
    println!("{:?}", lens("a,bb,,ccc").collect::<Vec<_>>());
    println!("{}", "x,y,z".split(',').count_all());
}
