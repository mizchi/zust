struct Wrapper(u32);
impl Wrapper {
    fn deref(&self) -> &u32 { &self.0 }
}
fn takes_number(_: &u32) {}
fn main() {
    let w = Wrapper(4);
    let r = &w;
    takes_number(r);
}
