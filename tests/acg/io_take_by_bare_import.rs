// `use std::io::Take;`: Read's adapter by its bare name, beside Iterator's `iter::Take`.
use std::io::{Read, Take};
use std::iter;

struct Limited<'a> {
    inner: Take<&'a [u8]>,
}

fn open(data: &[u8], n: u64) -> Take<&[u8]> {
    data.take(n)
}

fn first<I: Iterator<Item = u8>>(it: iter::Take<I>) -> Vec<u8> {
    it.collect()
}

fn main() {
    let data = b"hello world";
    let mut l = Limited { inner: open(&data[..], 5) };
    let mut s = String::new();
    l.inner.read_to_string(&mut s).unwrap();
    println!("{s} {}", l.inner.limit());
    println!("{:?}", first(data.iter().copied().take(3)));
}
