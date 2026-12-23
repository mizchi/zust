// Early exit drops an initialized prefix in reverse order. A borrowed slice
// of a completed array keeps the elements alive in their original order.
struct Guard(u8);
impl Drop for Guard {
    fn drop(&mut self) { println!("{}", self.0); }
}
fn check(stop: bool) {
    loop {
        let _slice = &[Guard(1), Guard(2), { if stop { break } Guard(3) }][..];
        println!("complete");
        break;
    }
}
fn main() {
    check(true);
    check(false);
}
