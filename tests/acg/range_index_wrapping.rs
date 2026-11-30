// #304: a Range value as an index (quick-xml's `slice[(*r).clone()] == slice[key.clone()]`), and Wrapping /
// Saturating arithmetic, `q += 1` with an integer on the right too (toml_writer)
use std::num::{Saturating, Wrapping};
struct Attr { key: std::ops::Range<usize> }
fn main() {
    wrap();
    let s = [1u8, 2, 3, 4, 5];
    let r = &(1..3);
    let key = 1..3;
    println!("{}", s[(*r).clone()] == s[key.clone()]);
    let a = Attr { key: 2..4 };
    let t = "hello world";
    let w = 6..11;
    let v = vec![9, 8, 7, 6];
    println!("{:?} {} {:?} {:?}", &s[a.key.clone()], &t[w.clone()], &v[..2], &v[a.key.clone()]);
    let mut m = [0u8; 4];
    let z = 1..3;
    m[z].copy_from_slice(&[5, 6]);
    println!("{:?}", m);
}
fn wrap() {
    let mut q = Saturating(254u8);
    q += 1;
    q += Saturating(9);
    let n: u8 = 3;
    let mut z = Saturating(2u8);
    z -= n;
    z -= Saturating(1);
    let mut w = Wrapping(250u8);
    w += 10;
    w *= Wrapping(3);
    let mut i = Saturating(i32::MAX);
    i += 5;
    let x = Wrapping(i64::MIN) - Wrapping(1);
    let y = Saturating(100u16) * Saturating(1000);
    println!("{} {} {} {} {} {}", q.0, z.0, w.0, i.0, x.0, y.0);
}
