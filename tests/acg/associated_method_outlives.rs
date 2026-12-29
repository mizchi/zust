trait Readable {
    type Target;
    fn subscribers(&self) -> u32
    where
        Self::Target: 'static;
}
struct Signal<'a, T, U>(&'a T, U);
impl<'a, T, U> Readable for Signal<'a, T, U> {
    type Target = T;
    fn subscribers(&self) -> u32
    where
        T: 'static,
    {
        4
    }
}
fn main() {
    let x = 5;
    println!("{}", Signal(&x, 6).subscribers())
}
