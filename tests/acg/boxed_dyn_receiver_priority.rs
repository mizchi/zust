trait Encode {
    fn encode(self) -> u8;
}
trait Object: Encode {
    fn encode(self: Box<Self>) -> u8;
}
impl<T: Encode> Object for T {
    fn encode(self: Box<Self>) -> u8 {
        (*self).encode()
    }
}
struct Num(u8);
impl Encode for Num {
    fn encode(self) -> u8 {
        self.0
    }
}
fn main() {
    let x: Box<dyn Object> = Box::new(Num(42));
    println!("{}", x.encode());
}
