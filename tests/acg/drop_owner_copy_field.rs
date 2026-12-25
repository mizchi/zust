struct G(u8, String);
impl Drop for G {
    fn drop(&mut self) {
        println!("drop G");
    }
}
fn main() {
    let g = G(7, String::new());
    let c = move || g.0 + 1;
    println!("{}", c());
    drop(c);
    println!("end");
}
