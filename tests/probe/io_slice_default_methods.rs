use std::io::{Read, Write};
fn rd<R: Read>(r: &mut R) -> usize {
    let mut b = [0u8; 2];
    r.read_exact(&mut b).unwrap();
    let mut v = Vec::new();
    r.read_to_end(&mut v).unwrap();
    v.len()
}
fn wr<W: Write>(w: &mut W) {
    w.write_all(&[3u8, 4]).unwrap();
    w.flush().unwrap();
}
fn main() {
    drained();
    let d = [1u8, 2, 3, 4, 5];
    let mut r = &d[..];
    let mut b = [0u8; 1];
    r.read_exact(&mut b).unwrap();
    println!("{} {}", b[0], r.len());
    println!("{}", rd(&mut r));
    let mut m = [0u8; 4];
    let mut w = &mut m[..];
    w.write_all(&[1u8, 2]).unwrap();
    w.flush().unwrap();
    wr(&mut w);
    println!("{:?}", m);
}


fn drained() {
    let d = [1u8, 2, 3];
    let mut r = &d[..];
    let mut v = Vec::new();
    r.read_to_end(&mut v).unwrap();
    let rr = &mut r;
    let mut w = Vec::new();
    rr.read_to_end(&mut w).unwrap();
    println!("{} {}", v.len(), w.len());
}
