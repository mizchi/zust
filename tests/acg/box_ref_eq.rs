// `&Box<T>` == `&Box<T>` compares the values (syn's gen/eq.rs, `ReturnType::Type(_, self1)`)
pub struct Ty(pub u8);
impl PartialEq for Ty {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
pub enum Ret {
    Default,
    Type(u8, Box<Ty>),
}
impl PartialEq for Ret {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Ret::Default, Ret::Default) => true,
            (Ret::Type(_, a), Ret::Type(_, b)) => a == b,
            _ => false,
        }
    }
}
fn main() {
    let x = Ret::Type(0, Box::new(Ty(3)));
    let y = Ret::Type(1, Box::new(Ty(3)));
    let z = Ret::Type(1, Box::new(Ty(4)));
    println!("{} {} {}", x == y, x == z, Ret::Default == Ret::Default);
}
