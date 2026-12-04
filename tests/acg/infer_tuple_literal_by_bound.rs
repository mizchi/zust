trait Tr {
    fn show(&self) -> String;
}
impl Tr for u16 {
    fn show(&self) -> String {
        format!("u16 {}", self)
    }
}
impl Tr for (&str, u16) {
    fn show(&self) -> String {
        format!("pair {} {}", self.0, self.1)
    }
}
impl Tr for (u8, i64) {
    fn show(&self) -> String {
        format!("two {} {}", self.0, self.1)
    }
}
impl Tr for (bool, u8) {
    fn show(&self) -> String {
        format!("flag {} {}", self.0, self.1)
    }
}
fn f<T: Tr>(t: T) -> String {
    t.show()
}
fn main() {
    println!("{}", f(7));
    println!("{}", f(("a", 80)));
    println!("{}", f((true, 3)));
    println!("{}", f((0xfe, -3)));
    println!("{}", f((1u8, 2)));
    println!("{}", f((("b"), (443))));
}
