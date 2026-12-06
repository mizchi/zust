#![no_std]

extern crate std;
use std::boxed::Box;

use std::{ops, str};

struct Text(&'static str);
impl ops::Deref for Text {
    type Target = str;
    fn deref(&self) -> &str { str::from_utf8(self.0.as_bytes()).unwrap() }
}

enum Inner {
    Other(Box<Text>),
    Standard,
}

struct Outer {
    inner: Inner,
}

impl Outer {
    fn as_str(&self) -> &str {
        use self::Inner::*;
        match self.inner {
            Other(ref text) => &text[..],
            Standard => "static",
        }
    }
}

impl PartialEq for Outer {
    fn eq(&self, other: &Self) -> bool {
        use self::Inner::*;
        match (&self.inner, &other.inner) {
            (Other(a), Other(b)) => a.eq_ignore_ascii_case(b),
            (Standard, Standard) => true,
            _ => false,
        }
    }
}

fn main() {
    let a = Outer { inner: Inner::Other(Box::new(Text("ABé"))) };
    let b = Outer { inner: Inner::Other(Box::new(Text("abé"))) };
    let c = Outer { inner: Inner::Standard };
    std::println!("{} {} {}", a.as_str(), a == b, c.as_str());
}
