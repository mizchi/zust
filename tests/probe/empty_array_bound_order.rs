// bounds that each pick one impl, in either order and five at once: empty cursors before and after filled ones
use std::io::Read;
fn both<A: Read, B: Read>(mut a: A, mut b: B) -> usize {
    let mut buf = [0u8; 4];
    a.read(&mut buf).unwrap() + b.read(&mut buf).unwrap()
}
fn five<A: Read, B: Read, C: Read, D: Read, E: Read>(a: A, b: B, c: C, d: D, e: E) -> usize {
    both(a, b) + both(c, d) + both(e, std::io::Cursor::new([9u8]))
}
fn main() {
    let x = std::io::Cursor::new([]);
    let y = std::io::Cursor::new([1u8, 2]);
    println!("{}", both(x, y));
    let p = std::io::Cursor::new([3u8]);
    let q = std::io::Cursor::new([]);
    println!("{}", both(p, q));
    let c = [std::io::Cursor::new([]), std::io::Cursor::new([]), std::io::Cursor::new([])];
    let [c1, c2, c3] = c;
    println!("{}", five(c1, std::io::Cursor::new([1u8]), c2, std::io::Cursor::new([2u8, 3]), c3));
    println!("{}", five(std::io::Cursor::new([1u8]), std::io::Cursor::new([]), std::io::Cursor::new([]), std::io::Cursor::new([]), std::io::Cursor::new([4u8; 5])));
}
