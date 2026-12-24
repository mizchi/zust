struct Fd(u32);
impl Drop for Fd {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
fn main() {
    let x = Fd(1);
    let y = Box::new(move || x)();
    println!("{}", y.0);
}
