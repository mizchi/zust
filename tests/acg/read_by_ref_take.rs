use std::io::{self, Cursor, Read};
fn copy<R: Read>(input: &mut R, buf: &mut [u8]) -> io::Result<u64> {
    io::copy(&mut input.by_ref().take(3), &mut Cursor::new(buf))
}
fn main() {
    let mut input = Cursor::new(&b"abcd"[..]);
    let mut buf = [0u8; 4];
    let n = copy(&mut input, &mut buf).unwrap();
    assert_eq!(input.by_ref().take(0).read(&mut buf).unwrap(), 0);
    println!("{} {:?} {}", n, buf, input.position());
}
