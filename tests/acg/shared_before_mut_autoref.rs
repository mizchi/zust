#![allow(dead_code)]
trait Extension {
    fn to_string(&mut self) -> u32;
    fn clone(&mut self) -> u32;
}
impl<T> Extension for &T {
    fn to_string(&mut self) -> u32 { 1 }
    fn clone(&mut self) -> u32 { 1 }
}
fn main() {
    let st = "abc";
    let i = 5i32;
    println!("{:?} {:?}", (&st).to_string(), (&i).clone());
}
