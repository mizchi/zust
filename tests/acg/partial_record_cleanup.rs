struct Trace(u8);
impl Drop for Trace {
    fn drop(&mut self) { println!("{}", self.0); }
}
struct Pair { a: Trace, b: Trace, c: Trace }
fn paint(stop: bool) {
    let _x = Pair { b: Trace(2), a: Trace(1), c: { if stop { return } Trace(3) } };
}
fn main() {
    paint(true);
    paint(false);
    loop {
        let _ = (Trace(4), Trace(5), break);
    }
}
