#[allow(dead_code)]
enum E { Acquire, Other }
use E::*;
struct Acquire { n: u8 }
fn main() {
    let x = Acquire { n: 1 };
    let _ = matches!(x, Acquire);
    println!("{}", x.n);
}
