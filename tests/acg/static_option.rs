trait Static<T: Copy>: Copy {
    fn val(self) -> T;
}
#[derive(Copy, Clone)]
struct Os<T>(T);
impl<T: Copy> Static<Option<T>> for Os<T> {
    fn val(self) -> Option<T> {
        Some(self.0)
    }
}
fn f<P: Static<Option<u8>>>(p: P) -> u8 {
    p.val().unwrap()
}
fn main() {
    println!("{}", f(Os(4)));
}
