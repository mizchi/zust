// `r.take(1)` of `r: &mut &[u8]` in a loop (tar's `io::copy(&mut file.take(n), dst)` in builder.rs): Read::take of
// `&mut R` takes the `&mut R` by value, which a place reborrows (`(&mut *r).take(1)`), so `r` is still usable after.
// An iterator's (`it.take(1)` of `it: &mut IntoIter<u8>`) too. "use of moved value: `r`" before.
use std::io::Read;
fn f(it: &mut std::vec::IntoIter<u8>) -> usize {
    let mut n = 0;
    for _ in 0..2 {
        n += it.take(1).count();
    }
    n
}
fn g(r: &mut &[u8]) -> usize {
    let mut n = 0;
    for _ in 0..2 {
        let mut buf = Vec::new();
        n += r.take(1).read_to_end(&mut buf).unwrap();
    }
    n
}
fn main() {
    let mut it = vec![1u8, 2, 3].into_iter();
    let mut s: &[u8] = b"xyz";
    println!("{} {} {:?}", f(&mut it), g(&mut s), s);
}
