use std::io::{BufRead, BufReader, Cursor};
fn main() {
    let mut b = BufReader::new(Cursor::new(vec![1u8, 2, 3, 4]));
    let mut out = vec![9u8];
    for _ in 0..3 {
        println!("{} {:?}", b.read_until(2, &mut out).unwrap(), out);
    }
}
