// `Self` in a method's Fn bound is the impl's self type: a closure's parameter and a generic fn item's type
// parameter are inferred from it (serde_json's `parse_str_bytes(scratch, true, as_str)`)
mod plain {
    pub struct S<'a> {
        pub v: &'a [u8],
    }
    pub trait Len {
        fn len(&self) -> usize;
    }
    impl<'a> Len for S<'a> {
        fn len(&self) -> usize {
            self.v.len()
        }
    }
    fn generic<R: Len>(r: &R, k: usize) -> usize {
        r.len() + k
    }
    impl<'a> S<'a> {
        fn inline<F: FnOnce(&Self, usize) -> usize>(&self, f: F) -> usize {
            f(self, 1)
        }
        fn clause<F>(&self, f: F) -> usize
        where
            F: FnOnce(&Self, usize) -> usize,
        {
            f(self, 2)
        }
    }
    pub fn run() {
        let s = S { v: b"abc" };
        println!("{}", s.inline(|x, k| x.v.len() + k));
        println!("{}", s.clause(|x, k| x.v.len() + k));
        println!("{}", s.inline(generic));
        println!("{}", s.clause(generic));
    }
}
type Result<T> = std::result::Result<T, String>;
pub trait Read<'de> {
    fn position(&self) -> usize;
    fn parse_str<'s>(&'s mut self, scratch: &'s mut Vec<u8>) -> Result<Reference<'de, 's, str>>;
    fn parse_str_raw<'s>(&'s mut self, scratch: &'s mut Vec<u8>) -> Result<Reference<'de, 's, [u8]>>;
}
pub struct SliceRead<'a> {
    slice: &'a [u8],
    index: usize,
}
impl<'a> SliceRead<'a> {
    fn parse_str_bytes<'s, T, F>(&'s mut self, scratch: &'s mut Vec<u8>, validate: bool, result: F) -> Result<Reference<'a, 's, T>>
    where
        T: ?Sized + 's,
        F: for<'f> FnOnce(&'s Self, &'f [u8]) -> Result<&'f T>,
    {
        let start = self.index;
        while self.index < self.slice.len() && self.slice[self.index] != b'"' {
            self.index += 1;
        }
        if validate && scratch.is_empty() {
            let borrowed = &self.slice[start..self.index];
            self.index += 1;
            result(self, borrowed).map(Reference::Borrowed)
        } else {
            scratch.extend_from_slice(&self.slice[start..self.index]);
            self.index += 1;
            result(self, scratch).map(Reference::Copied)
        }
    }
}
impl<'a> Read<'a> for SliceRead<'a> {
    fn position(&self) -> usize {
        self.index
    }
    fn parse_str<'s>(&'s mut self, scratch: &'s mut Vec<u8>) -> Result<Reference<'a, 's, str>> {
        self.parse_str_bytes(scratch, true, as_str)
    }
    fn parse_str_raw<'s>(&'s mut self, scratch: &'s mut Vec<u8>) -> Result<Reference<'a, 's, [u8]>> {
        self.parse_str_bytes(scratch, false, |_, bytes| Ok(bytes))
    }
}
pub struct StrRead<'a> {
    delegate: SliceRead<'a>,
}
impl<'a> Read<'a> for StrRead<'a> {
    fn position(&self) -> usize {
        self.delegate.position()
    }
    fn parse_str<'s>(&'s mut self, scratch: &'s mut Vec<u8>) -> Result<Reference<'a, 's, str>> {
        self.delegate.parse_str_bytes(scratch, true, |_, bytes| Ok(unsafe { std::str::from_utf8_unchecked(bytes) }))
    }
    fn parse_str_raw<'s>(&'s mut self, scratch: &'s mut Vec<u8>) -> Result<Reference<'a, 's, [u8]>> {
        self.delegate.parse_str_raw(scratch)
    }
}
fn as_str<'de, 's, R: Read<'de>>(read: &R, slice: &'s [u8]) -> Result<&'s str> {
    match std::str::from_utf8(slice) {
        Ok(s) => Ok(s),
        Err(_) => Err(format!("bad utf8 at {}", read.position())),
    }
}
fn reads() {
    let mut scratch = vec![];
    let mut r = SliceRead { slice: b"abc\"de\"\xff\"", index: 0 };
    println!("{}", &*r.parse_str(&mut scratch).unwrap());
    println!("{:?}", &*r.parse_str_raw(&mut scratch).unwrap());
    println!("{:?}", r.parse_str(&mut scratch).map(|s| s.len()));
    let mut s = StrRead { delegate: SliceRead { slice: b"xy\"z\"", index: 0 } };
    let mut scratch = vec![];
    println!("{}", &*s.parse_str(&mut scratch).unwrap());
    println!("{:?}", &*s.parse_str_raw(&mut scratch).unwrap());
}
use std::ops::Deref;
pub enum Reference<'b, 'c, T>
where
    T: ?Sized + 'static,
{
    Borrowed(&'b T),
    Copied(&'c T),
}
impl<'b, 'c, T> Deref for Reference<'b, 'c, T>
where
    T: ?Sized + 'static,
{
    type Target = T;
    fn deref(&self) -> &Self::Target {
        match *self {
            Reference::Borrowed(b) => b,
            Reference::Copied(c) => c,
        }
    }
}
fn main() {
    plain::run();
    reads();
}
