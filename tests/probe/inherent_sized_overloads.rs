struct W<T: ?Sized>(Box<T>);
impl<T> W<T> {
    fn f(&self) -> u8 { 1 }
    fn which() -> u8 { 3 }
    const N: u8 = 5;
}
impl W<str> {
    fn f(&self) -> u8 { 2 }
    fn which() -> u8 { 4 }
    const N: u8 = 6;
}
struct S(u8);
trait Other { unsafe fn f(&self); }
impl Other for S { unsafe fn f(&self) { println!("other"); } }
impl S { fn f(&self) { println!("inherent {}", self.0); } }
fn main() {
    let a = W(Box::new(5));
    let b: W<str> = W("x".into());
    println!("{} {}", a.f(), b.f());
    println!("{} {} {} {}", W::<i32>::which(), W::<str>::which(), W::<i32>::N, W::<str>::N);
    S(0).f();
}
