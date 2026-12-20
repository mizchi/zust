use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};
fn main() {
    let mut r = BufReader::new(Cursor::new(vec![1u8, 2, 3, 4]));
    let mut b = [0u8; 1];
    r.read_exact(&mut b).unwrap();
    println!("{} {}", r.stream_position().unwrap(), r.buffer().len());
    r.seek(SeekFrom::Current(1)).unwrap();
    r.read_exact(&mut b).unwrap();
    println!("{}", b[0]);
    r.rewind().unwrap();
    println!("{}", r.stream_position().unwrap());
}
