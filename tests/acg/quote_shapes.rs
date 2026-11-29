// Shapes the quote crate (and proc-macro2 under it) needs: a const generic `bool` argument of a trait
// (`impl Check<true> for S<true>`), `Display::fmt(&id[..], f)`, a `&CString` passed for a `&CStr`, `x.into()` typed by
// the fn's `U: Into<X>` bound, and two `Extend` impls told apart by the Item of `iter::once(..)` / `.map(S::f)`
use std::ffi::{CStr, CString};
use std::fmt;

pub struct HasIterator<const B: bool>;

pub trait CheckHasIterator<const B: bool>: Sized {
    fn check(self) -> bool {
        B
    }
}

impl CheckHasIterator<true> for HasIterator<true> {}

pub trait Width<const N: usize> {
    fn width(&self) -> usize {
        N
    }
}

struct W;
impl Width<4> for W {}

struct Id(String);

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let id = self.0.clone();
        if let Some(id) = id.strip_prefix("r#") {
            fmt::Display::fmt(id, f)
        } else {
            fmt::Display::fmt(&id[..], f)
        }
    }
}

fn c_len(c: &CStr) -> usize {
    c.to_bytes().len()
}

#[derive(Debug, Clone, Default)]
struct Tree(u8);

impl From<u8> for Tree {
    fn from(b: u8) -> Tree {
        Tree(b)
    }
}

#[derive(Debug, Clone, Default)]
struct Inner(Vec<u8>);

impl Extend<Tree> for Inner {
    fn extend<I: IntoIterator<Item = Tree>>(&mut self, tokens: I) {
        for t in tokens {
            self.0.push(t.0);
        }
    }
}

impl Extend<Inner> for Inner {
    fn extend<I: IntoIterator<Item = Inner>>(&mut self, streams: I) {
        for s in streams {
            self.0.extend(s.0);
        }
    }
}

#[derive(Debug, Clone, Default)]
struct Outer {
    inner: Inner,
}

impl Outer {
    fn unwrap_inner(self) -> Inner {
        self.inner
    }
}

impl Extend<Tree> for Outer {
    fn extend<I: IntoIterator<Item = Tree>>(&mut self, tokens: I) {
        self.inner.extend(tokens);
    }
}

impl Extend<Outer> for Outer {
    fn extend<I: IntoIterator<Item = Outer>>(&mut self, streams: I) {
        self.inner.extend(streams.into_iter().map(|s| s.inner));
    }
}

trait StreamExt {
    fn append<U: Into<Tree>>(&mut self, token: U);
    fn append_all<I: IntoIterator<Item = Outer>>(&mut self, streams: I);
}

impl StreamExt for Outer {
    fn append<U: Into<Tree>>(&mut self, token: U) {
        self.extend(std::iter::once(token.into()));
    }
    fn append_all<I: IntoIterator<Item = Outer>>(&mut self, streams: I) {
        self.inner.extend(streams.into_iter().map(Outer::unwrap_inner));
    }
}

fn wrapped<U: Into<Tree>>(token: U) -> Vec<Tree> {
    vec![token.into()]
}

fn main() {
    println!("{} {}", HasIterator::<true>.check(), W.width());
    println!("[{}] [{}]", Id("abc".into()), Id("r#type".into()));
    let c = CString::new("hello").unwrap();
    let r: &CStr = &c;
    println!("{} {:?}", c_len(&c), r);
    println!("{:?}", wrapped(7u8));
    let mut o = Outer::default();
    o.extend(vec![Tree(1), Tree(2)]);
    let other = Outer { inner: Inner(vec![7, 8]) };
    o.extend(std::iter::once(other.clone()));
    o.append(5u8);
    o.append(Tree(6));
    o.append_all(std::iter::once(other.clone()));
    o.append_all(vec![other]);
    println!("{:?}", o);
}
