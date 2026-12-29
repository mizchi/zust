fn cold<F: FnOnce() -> T, T>(f: F) -> T {
    f()
}
#[derive(Clone, Copy)]
struct Cursor<'a> {
    s: &'a str,
}
impl<'a> Cursor<'a> {
    fn borrow(&self) -> &str {
        self.s
    }
}
fn tail<'a>(input: &'a str) -> &'a str {
    let x = Cursor { s: input };
    cold(|| x.borrow())
}
fn main() {
    println!("{}", tail("OK"))
}
