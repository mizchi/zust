// std's `From<..> for String` / `From<..> for Vec<T>` beside String's inherent `from(&str)`: a `char`, a `Cow`, a
// `Box<str>` argument, and the bounds `R: From<Cow<'a, str>>` / `R: From<Cow<'a, [u8]>>` (serde's borrow_cow_str /
// borrow_cow_bytes), with `From::from` as a value and called with a type parameter's result
use std::borrow::Cow;

fn conv<'a, R>(r: Result<Cow<'a, str>, u8>) -> Result<R, u8>
where
    R: From<Cow<'a, str>>,
{
    r.map(From::from)
}

fn conv_b<'a, R>(r: Result<Cow<'a, [u8]>, u8>) -> Result<R, u8>
where
    R: From<Cow<'a, [u8]>>,
{
    r.map(From::from)
}

fn conv_call<'a, R: From<Cow<'a, str>>>(c: Cow<'a, str>) -> R {
    From::from(c)
}

fn mk<R: From<&'static str>>() -> R {
    R::from("x")
}

fn mk_char<R: From<char>>(c: char) -> R {
    From::from(c)
}

fn main() {
    let s: Result<String, u8> = conv(Ok(Cow::Borrowed("hi")));
    let o: Result<String, u8> = conv(Ok(Cow::Owned(String::from("own"))));
    println!("{:?} {:?}", s, o);
    let v: Result<Vec<u8>, u8> = conv_b(Ok(Cow::Borrowed(&b"ab"[..])));
    let w: Result<Vec<u8>, u8> = conv_b(Ok(Cow::Owned(vec![1u8, 2])));
    println!("{:?} {:?}", v, w);
    let c: String = conv_call(Cow::Borrowed("call"));
    println!("{c}");
    let a: String = mk();
    let b: Vec<u8> = mk();
    println!("{a} {b:?}");
    let ch: String = mk_char('c');
    println!("{ch}");
    let d = String::from(Cow::Borrowed("cow"));
    let e: String = Cow::Borrowed("into").into();
    let f = String::from('f');
    let bx: Box<str> = Box::from("box");
    let g = String::from(bx);
    let h = Vec::from(Cow::Borrowed(&b"h"[..]));
    let i: Vec<u8> = From::from(Cow::Owned(vec![9u8]) as Cow<[u8]>);
    println!("{d} {e} {f} {g} {h:?} {i:?}");
}
