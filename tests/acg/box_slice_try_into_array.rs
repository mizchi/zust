// A `Box<[T]>` into a `Box<[T; N]>` by `try_into` (miniz_oxide's `vec![0; N].into_boxed_slice().try_into().unwrap()`):
// the same elements when the length is N, else the box back
use std::convert::TryInto;
struct H { dict: Box<[u8; 6]>, next: Box<[u16; 3]> }
fn main() {
    let h = H {
        dict: vec![7; 6].into_boxed_slice().try_into().unwrap(),
        next: vec![1u16, 2, 3].into_boxed_slice().try_into().unwrap(),
    };
    println!("{:?} {:?}", h.dict, h.next);
    let b: Box<[u8]> = vec![5; 3].into_boxed_slice();
    println!("{:?}", b);
    let r: Result<Box<[u8; 4]>, Box<[u8]>> = vec![1u8, 2, 3].into_boxed_slice().try_into();
    match r {
        Ok(b) => println!("ok {:?}", b),
        Err(b) => println!("err {:?} {}", b, b.len()),
    }
}
