// Read's by-value adapters through a deref to `[u8]` (tar's `data.chain(io::repeat(0).take(..))` of a `Cow<[u8]>` in
// builder.rs): `v.chain(..)`, `v.take(..)` and `v.bytes()` of a Vec<u8> or a Cow<[u8]> are `<&[u8] as Read>`'s, on
// `&*v`, and Read::chain is there. "no method `chain` on type `[u8]`" before.
use std::borrow::Cow;
use std::io::{self, Read};
fn main() {
    let v = vec![5u8, 6];
    let c: Cow<[u8]> = Cow::Borrowed(b"ab");
    let mut out: Vec<u8> = Vec::new();
    v.chain(&b"x"[..]).read_to_end(&mut out).unwrap();
    let mut out2: Vec<u8> = Vec::new();
    c.chain(io::repeat(0).take(1)).read_to_end(&mut out2).unwrap();
    let s: &[u8] = b"pq";
    let mut out3: Vec<u8> = Vec::new();
    s.chain(io::repeat(1).take(2)).read_to_end(&mut out3).unwrap();
    let mut out4: Vec<u8> = Vec::new();
    v.take(1).read_to_end(&mut out4).unwrap();
    println!("{:?} {:?} {:?} {:?}", out, out2, out3, out4);
    println!("{} {}", v.bytes().count(), c.bytes().map(|b| b.unwrap() as u32).sum::<u32>());
    let mut ch = s.chain(&v[..]);
    let mut b = [0u8; 3];
    let n = ch.read(&mut b).unwrap();
    println!("{} {:?} {}", n, b, ch.get_ref().1.len());
}
