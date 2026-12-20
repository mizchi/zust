#[derive(Debug)]
enum V {
    String(i32),
    Vec(u8),
}
use V::*;
fn main() {
    let a = String(3);
    let b = Vec(4);
    println!("{:?} {:?}", a, b);
}
