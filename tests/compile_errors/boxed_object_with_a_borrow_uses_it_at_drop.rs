trait Read {
    fn read(&self) -> u8;
}
struct S<'a>(&'a u8);
impl Read for S<'_> {
    fn read(&self) -> u8 {
        *self.0
    }
}
struct Holder<'a>(Box<dyn Read + 'a>);
fn main() {
    let h;
    let x = 3;
    h = Holder(Box::new(S(&x)));
    println!("{}", h.0.read());
}
