use std::io::{self, BufRead, IoSliceMut};
use std::pin::Pin;

fn read_one(mut input: Pin<&mut &[u8]>, out: &mut [u8]) -> usize {
    io::Read::read(&mut *input, out).unwrap()
}

fn read_many(mut input: Pin<&mut &[u8]>, out: &mut [IoSliceMut<'_>]) -> usize {
    std::io::Read::read_vectored(&mut *input, out).unwrap()
}

fn remaining<'a>(input: Pin<&'a mut &[u8]>) -> &'a [u8] {
    BufRead::fill_buf(input.get_mut()).unwrap()
}

fn skip(input: Pin<&mut &[u8]>) {
    io::BufRead::consume(input.get_mut(), 1);
}

fn main() {
    let mut input: &[u8] = b"abcdef";
    let mut first = [0u8; 1];
    let n = read_one(Pin::new(&mut input), &mut first);
    println!("{} {:?} {}", n, first, input.len());

    let mut second = [0u8; 1];
    let mut third = [0u8; 2];
    let mut buffers = [IoSliceMut::new(&mut second), IoSliceMut::new(&mut third)];
    let n = read_many(Pin::new(&mut input), &mut buffers);
    println!("{} {:?} {:?} {}", n, second, third, input.len());

    println!("{:?}", remaining(Pin::new(&mut input)));
    skip(Pin::new(&mut input));
    println!("{:?}", input);
}
