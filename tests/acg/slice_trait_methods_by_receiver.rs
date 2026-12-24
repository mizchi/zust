// A trait's methods for slices reached as combine's are: `self[..].parse_first(..)` of `impl ChoiceParser for [P;
// N]` borrows the slice `&mut` for the slice impl's `&mut self` method; `(**self).from_utf8()` of `impl StrLike for
// Vec<u8>` borrows the `[u8]` the Vec derefs to, and of `impl StrLike for &[u8]` takes the slice's impl (its `&self`
// at the by-value step), not its own again; `str::from_utf8(self)` in `impl StrLike for [u8]` is std's, not the
// trait's method of the name for str.
mod lib {
    pub use std::*;
}
use lib::str;

pub trait ChoiceParser {
    fn parse_first(&mut self, input: &str) -> Option<usize>;
    fn parse_partial(&mut self, input: &str) -> Option<usize>;
}
impl<P: AsRef<str>> ChoiceParser for [P] {
    fn parse_first(&mut self, input: &str) -> Option<usize> {
        self.iter().position(|p| input.starts_with(p.as_ref()))
    }
    fn parse_partial(&mut self, input: &str) -> Option<usize> {
        let found = self.parse_first(input)?;
        self.swap(0, found);
        Some(found)
    }
}
macro_rules! array_choice_parser {
    ($($t: tt)+) => {
        $(
        impl<P: AsRef<str>> ChoiceParser for [P; $t] {
            fn parse_first(&mut self, input: &str) -> Option<usize> {
                self[..].parse_first(input)
            }
            fn parse_partial(&mut self, input: &str) -> Option<usize> {
                self[1..].parse_partial(input).map(|i| i + 1)
            }
        }
        )+
    };
}
array_choice_parser!(2 3);

pub trait StrLike {
    fn from_utf8(&self) -> Option<&str>;
    fn tag(&self) -> &'static str;
}
impl StrLike for str {
    fn from_utf8(&self) -> Option<&str> {
        Some(self)
    }
    fn tag(&self) -> &'static str {
        "str"
    }
}
impl StrLike for Vec<u8> {
    fn from_utf8(&self) -> Option<&str> {
        (**self).from_utf8()
    }
    fn tag(&self) -> &'static str {
        "vec"
    }
}
impl<'a> StrLike for &'a [u8] {
    fn from_utf8(&self) -> Option<&str> {
        (**self).from_utf8()
    }
    fn tag(&self) -> &'static str {
        "ref"
    }
}
impl StrLike for [u8] {
    fn from_utf8(&self) -> Option<&str> {
        str::from_utf8(self).ok()
    }
    fn tag(&self) -> &'static str {
        "slice"
    }
}

fn main() {
    let mut words = ["ab", "cd", "ef"];
    println!("{:?} {:?} {:?}", words.parse_first("cdx"), words.parse_partial("efg"), words);
    let mut pair = [String::from("x"), String::from("y")];
    println!("{:?} {:?}", pair.parse_first("yes"), pair[..].parse_partial("x"));
    let mut v = vec!["q", "r"];
    println!("{:?} {:?}", v[..].parse_partial("r"), v);

    let bytes = b"hi".to_vec();
    let s: &[u8] = b"yo";
    println!("{:?} {:?} {:?} {:?}", bytes.from_utf8(), s.from_utf8(), (&s).from_utf8(), "s".from_utf8());
    println!("{:?} {:?}", StrLike::from_utf8(&[0xffu8][..]), StrLike::from_utf8(&b"ok"[..]));
    println!("{} {} {} {}", bytes.tag(), s.tag(), (&s).tag(), (*s).tag());
}
