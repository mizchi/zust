// `S: Index<RangeFrom<usize>, Output = S>` holds for `[u8]` and `str` (syn's lit.rs backslash_x)
use std::ops::{Index, RangeFrom};
fn byte<S: AsRef<[u8]> + ?Sized>(s: &S, idx: usize) -> u8 {
    let s = s.as_ref();
    if idx < s.len() { s[idx] } else { 0 }
}
fn skip2<S>(s: &S) -> (u8, &S)
where
    S: Index<RangeFrom<usize>, Output = S> + AsRef<[u8]> + ?Sized,
{
    (byte(s, 0), &s[2..])
}
fn main() {
    let v: &[u8] = b"abcd";
    let (b, rest) = skip2(v);
    let (c, srest) = skip2("wxyz");
    println!("{} {:?} {} {}", b, rest, c, srest);
}
