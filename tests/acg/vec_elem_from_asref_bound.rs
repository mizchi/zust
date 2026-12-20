// #2179: an empty Vec's element type from an `AsRef<[u8]>` / `Borrow<[u8]>` bound, the callee's own or one an impl's
// where clause adds (zstd's `Decoder::new(Cursor::new(Vec::new()))` through `impl<T: AsRef<[u8]>> Read for Cursor<T>`),
// by std's `impl<T> AsRef<[T]> for Vec<T>`, as for an array
use std::borrow::Borrow;
use std::io::{Cursor, Read};
fn read_all<R: Read>(mut r: R) -> String {
    let mut s = String::new();
    r.read_to_string(&mut s).unwrap();
    s
}
fn len_of<B: AsRef<[u8]>>(b: B) -> usize { b.as_ref().len() }
fn len_b<B: Borrow<[u8]>>(b: B) -> usize { b.borrow().len() }
fn takes_send<T: Send>(_: T) {}
struct Dec<R>(R);
impl<R: Read> Dec<R> {
    fn new(r: R) -> Self { Dec(r) }
}
fn main() {
    let s = read_all(Cursor::new(Vec::new()));
    println!("read {:?}", s);
    println!("{}", len_of(Vec::new()));
    println!("{}", len_b(Vec::new()));
    takes_send(Dec::new(Cursor::new(Vec::new())));
}
