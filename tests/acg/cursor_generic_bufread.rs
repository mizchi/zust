use std::io::{self, BufRead, Read, Seek, SeekFrom};
fn fill<T: AsRef<[u8]>>(c: &mut io::Cursor<T>) -> usize {
    let n = io::BufRead::fill_buf(c).unwrap().len();
    io::BufRead::consume(c, 1);
    n
}
fn seek<T: AsRef<[u8]>>(c: &mut io::Cursor<T>) -> u64 { io::Seek::seek(c, SeekFrom::End(-1)).unwrap() }
fn main() {
    let mut a = io::Cursor::new(vec![1u8, 2, 3]);
    let mut b = io::Cursor::new(&b"hello"[..]);
    let mut c = io::Cursor::new([7u8; 4]);
    println!("{} {} {}", fill(&mut a), fill(&mut b), fill(&mut c));
    println!("{} {} {}", seek(&mut a), seek(&mut b), seek(&mut c));
    let mut s = String::new();
    io::Cursor::new("x\ny\n").read_line(&mut s).unwrap();
    let mut buf = [0u8; 2];
    let k = b.read(&mut buf).unwrap();
    println!("{:?} {} {:?} {}", s, k, buf, a.stream_position().unwrap());
    let lines: Vec<String> = io::Cursor::new(String::from("p\nq")).lines().map(|l| l.unwrap()).collect();
    println!("{:?}", lines);
}
