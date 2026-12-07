use std::io::{IoSlice, Write};
use std::task::Poll;

fn poll_option(input: Poll<Option<Result<u8, &'static str>>>) -> Poll<Option<Result<u8, &'static str>>> {
    match input? {
        Poll::Ready(Some(value)) => Poll::Ready(Some(Ok(value + 1))),
        Poll::Ready(None) => Poll::Ready(None),
        Poll::Pending => Poll::Pending,
    }
}

fn poll_result(input: Poll<Result<u8, &'static str>>) -> Poll<Result<u8, &'static str>> {
    match input? {
        Poll::Ready(value) => Poll::Ready(Ok(value + 1)),
        Poll::Pending => Poll::Pending,
    }
}

fn main() {
    let mut bytes = [b'a', b'B', b'#', 0xfe];
    for byte in bytes.iter_mut() {
        byte.make_ascii_uppercase();
    }
    let mut ch = 'Q';
    ch.make_ascii_lowercase();
    println!("{:?} {}", bytes, ch);
    (&mut bytes[..2]).write_all(b"ok").unwrap();
    let mut remaining = &mut bytes[2..];
    let written = remaining.write(b"x").unwrap();
    let overflow = remaining.write_all(b"xx").unwrap_err();
    println!("{} {:?} {:?}", written, overflow.kind(), bytes);
    let mut vectored = [0u8; 4];
    let written = (&mut vectored[..])
        .write_vectored(&[IoSlice::new(b""), IoSlice::new(b"ab"), IoSlice::new(b"cde")])
        .unwrap();
    println!("{} {:?}", written, vectored);
    println!("{:?}", poll_option(Poll::Ready(Some(Ok(4)))));
    println!("{:?}", poll_option(Poll::Ready(Some(Err("failed")))));
    println!("{:?}", poll_option(Poll::Ready(None)));
    println!("{:?}", poll_option(Poll::Pending));
    println!("{:?}", poll_result(Poll::Ready(Ok(5))));
    println!("{:?}", poll_result(Poll::Ready(Err("failed"))));
    println!("{:?}", poll_result(Poll::Pending));
}
