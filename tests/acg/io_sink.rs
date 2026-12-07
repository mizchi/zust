use std::io::{self, IoSlice, Write};

fn main() {
    let mut sink: io::Sink = io::sink();
    println!("{}", sink.write(b"abcd").unwrap());
    println!("{}", sink.write_vectored(&[IoSlice::new(b"a"), IoSlice::new(b"bc")]).unwrap());
    sink.write_all(b"ignored").unwrap();
    sink.flush().unwrap();
    println!("{:?}", sink.clone());
}
