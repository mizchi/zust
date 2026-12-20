use std::io::{BufReader, Cursor, Read, Seek};
trait ReadSeek: Read + Seek {}
impl<T: Read + Seek> ReadSeek for T {}
fn take<R: Read>(mut r: R) -> u8 {
    let mut b = [0u8; 1];
    r.read_exact(&mut b).unwrap();
    b[0]
}
fn main() {
    let x: Box<dyn ReadSeek> = Box::new(Cursor::new(vec![3u8]));
    println!("{}", take(BufReader::new(x)));
}
