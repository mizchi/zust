use std::io::{self, BufRead, Read};

fn reader<R: Read>(_: &R) -> &'static str { "Read" }
fn buf_reader<R: BufRead>(_: &R) -> &'static str { "BufRead" }

fn main() {
    let mut c = (&b"ab"[..]).chain(&b"cd"[..]);
    println!("{} {}", reader(&c), buf_reader(&c));
    let mut s = String::new();
    c.read_to_string(&mut s).unwrap();
    println!("{}", s);
    let c2 = (&b"x\ny"[..]).chain(&b"z\n"[..]);
    for line in c2.lines() {
        println!("{:?}", line.unwrap());
    }
    let mut c3 = (&b"12"[..]).chain(&b"34"[..]);
    let mut buf = [0u8; 3];
    let n = c3.read(&mut buf).unwrap();
    println!("{} {:?}", n, &buf[..n]);
    let n = c3.read(&mut buf).unwrap();
    println!("{} {:?}", n, &buf[..n]);
    let (a, b) = c3.get_ref();
    println!("{:?} {:?}", a, b);

    // io::Repeat, written as a type
    let mut r: io::Repeat = io::repeat(b'z');
    let mut four = [0u8; 4];
    r.read_exact(&mut four).unwrap();
    println!("{:?} {:?}", r, std::str::from_utf8(&four).unwrap());
}
