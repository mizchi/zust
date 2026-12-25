struct Owner(u8);
impl Drop for Owner {
    fn drop(&mut self) {
        println!("owner");
    }
}
fn main() {
    let f = {
        let value = Owner(42);
        move || value.0
    };
    println!("{}", f());
}
