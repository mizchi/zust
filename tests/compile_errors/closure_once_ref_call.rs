// A closure that gives a capture away cannot be called through a reference to it.
struct Fd(u32);
impl Drop for Fd {
    fn drop(&mut self) {}
}
fn main() {
    let x = Fd(1);
    let c = move || x;
    let r = &c;
    let _ = r();
}
