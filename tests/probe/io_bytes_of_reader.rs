// io::Bytes<R> (serde_json's IoRead: `LineColIterator<io::Bytes<R>>`) beside str::Bytes<'a> (#266)
use std::io::{self, Cursor, Read};

struct LineCol<I> {
    iter: I,
    line: usize,
}

impl<I: Iterator<Item = io::Result<u8>>> Iterator for LineCol<I> {
    type Item = io::Result<u8>;
    fn next(&mut self) -> Option<io::Result<u8>> {
        let b = self.iter.next()?;
        if let Ok(b'\n') = b {
            self.line += 1;
        }
        Some(b)
    }
}

pub struct IoRead<R: io::Read> {
    iter: LineCol<io::Bytes<R>>,
}

impl<R: io::Read> IoRead<R> {
    fn new(r: R) -> Self {
        IoRead { iter: LineCol { iter: r.bytes(), line: 1 } }
    }
}

// (a reader that fails once with Interrupted, which Bytes reads past, and then with another error, which it yields)
struct Flaky {
    v: Vec<u8>,
    at: usize,
    calls: u32,
}

impl Read for Flaky {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.calls += 1;
        if self.calls == 2 {
            return Err(io::Error::from_raw_os_error(4));
        }
        if self.calls == 4 {
            return Err(io::Error::from_raw_os_error(22));
        }
        if self.at >= self.v.len() || buf.is_empty() {
            return Ok(0);
        }
        buf[0] = self.v[self.at];
        self.at += 1;
        Ok(1)
    }
}

fn bytes_of<R: Read>(r: R) -> io::Bytes<R> {
    r.bytes()
}

use std::io::Bytes;
type Raw = Bytes<Flaky>;

fn str_bytes(s: &str) -> std::str::Bytes<'_> {
    s.bytes()
}

fn main() {
    let mut r = IoRead::new(Cursor::new(b"ab\ncd\n".to_vec()));
    let mut n = 0;
    while let Some(b) = r.iter.next() {
        n += b.unwrap() as usize;
    }
    println!("{} {}", n, r.iter.line);
    let raw: Raw = bytes_of(Flaky { v: vec![1, 2, 3], at: 0, calls: 0 });
    for b in raw {
        match b {
            Ok(b) => println!("byte {}", b),
            Err(e) => println!("error {:?}", e.raw_os_error()),
        }
    }
    println!("{:?}", str_bytes("hi").collect::<Vec<_>>());
}
