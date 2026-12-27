fn cold<F: FnOnce() -> T, T>(f: F) -> T {
    f()
}
#[derive(Clone, Copy)]
struct Cursor<'a> {
    s: &'a str,
}
impl<'a> Cursor<'a> {
    fn read(self) -> &'a str {
        self.s
    }
}
fn tail<'a>(input: &'a str) -> &'a str {
    let local = String::from(input);
    let x = Cursor { s: &local };
    cold(|| x.read())
}
fn main() {
    println!("{}", tail("OK"))
}
