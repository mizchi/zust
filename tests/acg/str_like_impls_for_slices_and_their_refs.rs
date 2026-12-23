// combine's `StrLike`: one trait implemented for `str`, `&str`, `String`, `[u8]`, `&[u8]` and `Vec<u8>`, whose
// impls for the references and the owners go to the unsized one by `(**self).from_utf8()` (a `&&[u8]` or a
// `&Vec<u8>` to the place `[u8]`, borrowed as the method's `&self`), and whose `[u8]` one calls std's
// `str::from_utf8(self)` with `use std::str;`, not the trait's method of the name for `str`. A `&[u8]` receiver
// takes the `[u8]` impl's `&self` method at the probe's by-value step; a `&&[u8]` one takes the `&[u8]` impl's
use std::str;

pub trait StrLike {
    fn from_utf8(&self) -> Option<&str>;
}

impl StrLike for str {
    fn from_utf8(&self) -> Option<&str> {
        Some(self)
    }
}

impl<'a> StrLike for &'a str {
    fn from_utf8(&self) -> Option<&str> {
        Some(*self)
    }
}

impl StrLike for String {
    fn from_utf8(&self) -> Option<&str> {
        Some(self)
    }
}

impl StrLike for [u8] {
    fn from_utf8(&self) -> Option<&str> {
        str::from_utf8(self).ok()
    }
}

impl<'a> StrLike for &'a [u8] {
    fn from_utf8(&self) -> Option<&str> {
        (**self).from_utf8()
    }
}

impl StrLike for Vec<u8> {
    fn from_utf8(&self) -> Option<&str> {
        (**self).from_utf8()
    }
}

fn parse<S: StrLike + ?Sized>(s: &S) -> Option<u32> {
    s.from_utf8()?.parse().ok()
}

pub trait Width {
    fn width(&self) -> usize;
}

impl Width for [u8] {
    fn width(&self) -> usize {
        self.len() * 10
    }
}

impl<'a> Width for &'a [u8] {
    fn width(&self) -> usize {
        (**self).width() + 1
    }
}

fn total(v: &Vec<u8>) -> usize {
    (**v).width() + Width::width(&**v)
}

fn main() {
    let bytes = b"42".to_vec();
    let slice: &[u8] = &bytes;
    let bad = vec![0xffu8];
    println!("{:?} {:?} {:?} {:?}", bytes.from_utf8(), slice.from_utf8(), (&slice).from_utf8(), bad.from_utf8());
    println!("{:?} {:?} {:?}", "7".from_utf8(), (&"8").from_utf8(), String::from("9").from_utf8());
    println!("{:?} {:?} {:?} {:?}", parse(&bytes), parse(slice), parse("13"), parse(&bad[..]));
    println!("{} {} {}", slice.width(), (&slice).width(), total(&bytes));
    println!("{:?} {:?}", str::from_utf8(b"ok"), std::str::from_utf8(&bad).is_err());
}
