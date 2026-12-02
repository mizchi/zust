// chrono's shapes: a module and the fn it re-exports under the same name (`mod parse;` beside `pub use
// parse::{parse, ..};`, and `use parse::parse_rfc3339;` still through the module); a `&Box<str>`'s str methods and
// ranges; `<&[T; N]>::try_from` of a slice.
mod format {
    mod parse {
        pub(crate) fn parse_rfc3339(s: &str) -> usize {
            s.len()
        }
        pub fn parse(s: &str) -> usize {
            s.len() * 2
        }
        pub fn parse_and_remainder(s: &str) -> usize {
            s.len() * 3
        }
    }
    pub(crate) use parse::parse_rfc3339;
    pub use parse::{parse, parse_and_remainder};

    pub enum Item<'a> {
        Literal(&'a str),
        OwnedLiteral(Box<str>),
    }
}

mod datetime {
    use crate::format::{parse, parse_and_remainder, parse_rfc3339};
    pub fn from(s: &str) -> usize {
        parse_rfc3339(s) + parse(s) + parse_and_remainder(s)
    }
}

use format::Item;

fn eat<'a>(s: &'a str, i: &Item) -> Option<&'a str> {
    match *i {
        Item::Literal(p) => s.strip_prefix(p),
        Item::OwnedLiteral(ref prefix) => {
            if s.len() < prefix.len() || !s.starts_with(&prefix[..]) {
                return None;
            }
            Some(&s[prefix.len()..])
        }
    }
}

fn info(b: &Box<str>) -> (usize, bool, String, Box<str>, usize) {
    (b.len(), b.is_empty(), b.to_uppercase(), b.clone(), (&b[1..]).len())
}

fn two(b: &[u8]) -> u8 {
    let f = <&[u8; 2]>::try_from(&b[..2]).unwrap();
    f[0] + f[1]
}

fn main() {
    println!("{}", datetime::from("abc"));
    let o = Item::OwnedLiteral(String::from("he").into_boxed_str());
    println!("{:?} {:?} {:?}", eat("hello", &o), eat("hx", &o), eat("lit", &Item::Literal("li")));
    let b: Box<str> = Box::from("hello");
    println!("{:?}", info(&b));
    let r = &&b;
    println!("{} {}", r.len(), &b[..2]);
    println!("{} {}", two(&[3, 4, 5]), <&[u8; 4]>::try_from(&[1u8, 2][..]).is_err());
}
