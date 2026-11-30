// A range of an array behind a Box, `b.dict[a..b]` with `dict: Box<[u8; N]>` (miniz_oxide's HashBuffers): a slice,
// with a slice's methods
use std::convert::TryInto;
struct H { dict: Box<[u8; 8]> }
struct D { b: H }
fn main() {
    let mut d = D { b: H { dict: Box::new([1, 1, 1, 2, 3, 4, 5, 6]) } };
    let n = d.b.dict[0..5].iter().take_while(|&x| *x == 1).count();
    let w: [u8; 4] = d.b.dict[2..6].try_into().unwrap();
    d.b.dict[0..2].copy_from_slice(&[9, 9]);
    println!("{} {:?} {:?} {}", n, w, d.b.dict, u32::from_le_bytes(w));
}
