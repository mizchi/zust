// `get` / `get_mut` with a range in a variable or a field (#304): a slice's, a Vec's, an array's, and str's / String's
// `get` of any range (rustc's SliceIndex), the range's bounds typed usize from the call
use std::ops::{Range, RangeFrom, RangeTo};

struct Span {
    r: Range<usize>,
}

fn sub(b: &[u8], r: Range<usize>) -> Option<&[u8]> {
    b.get(r)
}

fn from(b: &[u8], r: RangeFrom<usize>) -> Option<&[u8]> {
    b.get(r)
}

fn to(b: &mut [u8], r: RangeTo<usize>) -> Option<&mut [u8]> {
    b.get_mut(r)
}

fn main() {
    let v = vec![1u8, 2, 3, 4];
    let sp = Span { r: 1..3 };
    println!("{:?} {:?} {:?}", sub(&v, 0..2), sub(&v, 3..9), from(&v, 2..));
    println!("{:?} {:?}", v.get(sp.r.clone()), v[..].get(sp.r.clone()));
    let r = 0..2;
    println!("{:?} {:?}", v.get(r.clone()), v.as_slice().get(r));
    let mut w = vec![5u8, 6, 7];
    if let Some(s) = to(&mut w, ..2) {
        s[0] = 9;
    }
    let t = to(&mut w, ..4).is_none();
    println!("{:?} {:?}", w, t);
    let a = [1, 2, 3, 4];
    let i = 1..=2;
    let j: std::ops::RangeToInclusive<usize> = ..=1;
    let k: std::ops::RangeTo<usize> = ..1;
    println!("{:?} {:?} {:?} {:?}", a.get(i), a.get(j), a.get(k), a.get(2..=9));
    let s = "héllo";
    let r = 1..3;
    println!("{:?} {:?} {:?} {:?}", s.get(0..1), s.get(1..2), s.get(r), s.get(3..));
    let st = String::from("abcdef");
    println!("{:?} {:?} {:?} {:?}", st.get(..2), st.get(2..=3), st.get(..), st.get(4..9));
}
