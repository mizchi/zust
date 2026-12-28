//! A method of a type parameter through a field: of a trait with a blanket impl and others, the impl that the bound's
//! arguments name (quick-xml's `self.reader.read_text(buf)` of `R: XmlSource<'i, B>`)
use std::io::{BufRead, Cursor, Read, Result};

trait Source<'r, B> {
    fn read_it(&mut self, buf: B, at: &mut u64) -> Option<&'r [u8]>;
}

impl<'b, R: BufRead> Source<'b, &'b mut Vec<u8>> for R {
    fn read_it(&mut self, buf: &'b mut Vec<u8>, at: &mut u64) -> Option<&'b [u8]> {
        let mut byte = [0];
        while self.read(&mut byte).ok()? == 1 {
            *at += 1;
            buf.push(byte[0]);
        }
        Some(&buf[..])
    }
}

impl<'a> Source<'a, ()> for &'a [u8] {
    fn read_it(&mut self, _: (), at: &mut u64) -> Option<&'a [u8]> {
        *at += 100;
        let (first, rest) = self.split_first()?;
        *self = rest;
        Some(if *first == b'a' { rest } else { &[] })
    }
}

struct Own(Cursor<Vec<u8>>);

impl Read for Own {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        self.0.read(buf)
    }
}

impl BufRead for Own {
    fn fill_buf(&mut self) -> Result<&[u8]> {
        self.0.fill_buf()
    }
    fn consume(&mut self, n: usize) {
        self.0.consume(n)
    }
}

impl<'a> Source<'a, ()> for Own {
    fn read_it(&mut self, _: (), at: &mut u64) -> Option<&'a [u8]> {
        *at += 1000;
        Some(b"own")
    }
}

impl<'a> Source<'a, u8> for Own {
    fn read_it(&mut self, by: u8, at: &mut u64) -> Option<&'a [u8]> {
        *at += by as u64;
        Some(b"by")
    }
}

struct Reader<R> {
    reader: R,
    at: u64,
}

impl<R> Reader<R> {
    fn new(reader: R) -> Self {
        Reader { reader, at: 0 }
    }

    fn text<'i, B>(&mut self, buf: B) -> (usize, u64)
    where
        R: Source<'i, B>,
    {
        let length = self.reader.read_it(buf, &mut self.at).unwrap().len();
        (length, self.at)
    }

    fn by_reference<'i, B>(&mut self, buf: B) -> usize
    where
        R: Source<'i, B>,
    {
        let reader = &mut self.reader;
        reader.read_it(buf, &mut self.at).unwrap().len()
    }
}

fn main() {
    let mut buf: Vec<u8> = Vec::new();
    println!("{:?}", Reader::new(&b"abcd"[..]).text(()));
    println!("{}", Reader::new(&b"bcd"[..]).by_reference(()));
    println!("{:?}", Reader::new(Cursor::new(vec![1u8, 2])).text(&mut buf));
    println!("{:?}", Reader::new(Own(Cursor::new(vec![1u8, 2]))).text(()));
    println!("{:?}", Reader::new(Own(Cursor::new(vec![1u8, 2]))).text(7u8));
    println!("{:?}", Reader::new(Own(Cursor::new(vec![1u8, 2]))).text(&mut buf));
    println!("{}", Reader::new(Own(Cursor::new(vec![1u8, 2]))).by_reference(()));
    println!(
        "{}",
        Reader::new(Own(Cursor::new(vec![1u8, 2, 3]))).by_reference(&mut buf)
    );
}
