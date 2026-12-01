// `c.encode_utf8(&mut buf)`: the UTF-8 bytes at the start of buf as a str (syn's lit.rs), and an option's iterator
// cloned, its len, reversed
fn main() {
    let mut out: Vec<u8> = Vec::new();
    for ch in ['a', 'é', '€', '😀'] {
        out.extend_from_slice(ch.encode_utf8(&mut [0u8; 4]).as_bytes());
        let mut buf = [0u8; 4];
        let n = ch.encode_utf8(&mut buf).len();
        let s = ch.encode_utf8(&mut buf);
        println!("{} {} {}", s, s.len(), n);
        println!("{:?}", &buf[..n]);
    }
    println!("{:?} {}", out, String::from_utf8(out.clone()).unwrap());
    let o = Some(3u8);
    let it = o.iter();
    let c = it.clone();
    println!("{} {:?}", c.len(), it.copied().rev().collect::<Vec<u8>>());
}
