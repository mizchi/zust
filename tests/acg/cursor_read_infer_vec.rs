use std::io::{Cursor, Read};

fn read_all<R: Read>(mut r: R) -> String {
    let mut s = String::new();
    r.read_to_string(&mut s).unwrap();
    s
}

fn main() {
    // zstd 0.14.5: `_assert_send(Decoder::new(Cursor::new(Vec::new())))`
    let s = read_all(Cursor::new(Vec::new()));
    println!("read {:?}", s);
}
