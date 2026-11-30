// #302: a `&Box<X>` / `&mut Box<X>` argument for a generic's `&T`-shaped parameter is deref-coerced, the parameter
// solved from the expected result (`mem::replace`, `slice::from_ref`: regex-syntax) or from X (`&[u8; N]`: miniz_oxide)
use std::mem;
use std::slice;
const fn read_u16_le<const N: usize>(s: &[u8; N], pos: usize) -> u16 {
    s[pos] as u16 | ((s[pos + 1] as u16) << 8)
}
fn subs(sub: &Box<u32>) -> &[u32] {
    slice::from_ref(sub)
}
fn main() {
    let dict: Box<[u8; 4]> = Box::new([1, 2, 3, 4]);
    println!("{}", read_u16_le(&dict, 1));
    println!("{:?}", subs(&Box::new(5)));
    let mut stack: Vec<u32> = vec![];
    let mut b = Box::new(7u32);
    stack.push(mem::replace(&mut b, 8));
    println!("{:?} {}", stack, b);
}
