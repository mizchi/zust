trait Tr {
    fn a(&self) -> u32;
    fn b(self: Box<Self>) -> u32 {
        self.a() + 10
    }
}
struct S;
impl Tr for S {
    fn a(&self) -> u32 {
        5
    }
}
impl<'x, T: Tr + ?Sized> Tr for &'x T {
    fn a(&self) -> u32 {
        (**self).a()
    }
}
fn main() {
    println!("{}", Box::new(&S).b());
}
