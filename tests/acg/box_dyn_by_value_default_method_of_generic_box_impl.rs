trait Tr {
    fn get(&self) -> i32;
    fn wrap(self) -> W<Self> where Self: Sized { W(self) }
}
struct W<T>(T);
impl<T: Tr + ?Sized> Tr for Box<T> {
    fn get(&self) -> i32 { (**self).get() + 100 }
}
struct A;
impl Tr for A {
    fn get(&self) -> i32 { 7 }
}
fn main() {
    let b: Box<dyn Tr> = Box::new(A);
    let w = b.wrap();
    println!("{}", w.0.get());
}
