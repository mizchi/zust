trait Read: Sized {
    fn map<F: FnOnce(i32) -> i32>(self, f: F) -> i32 {
        f(10)
    }
}
impl Read for &[u8] {}
fn main() {
    let v = (b"abc").map(|n| n + 1);
    println!("{:?}", v);
}
