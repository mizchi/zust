#[derive(Debug)]
struct S { a: u32, b: u8 }
impl S { const fn styled() -> S { S { a: 7, b: 1 } } }
trait Mk { fn mk() -> Self; }
impl Mk for &'_ S { fn mk() -> Self { const X: S = S::styled(); &X } }
impl Default for &'_ S { fn default() -> Self { const X: S = S { a: 3, b: 4 }; &X } }
fn main() {
    let a = <&S as Mk>::mk(); println!("{:?}", a);
    let b = <&S as Default>::default(); println!("{:?}", b);
}
