// A loop's parenthesized pattern `for (Name) in ..` beside named-field structs `Name` in two modules: the binding and
// its use keep one name (the rename filter's `for (` is an impl's self type only, `impl Tr for (m::Name)`)
mod m {
    pub struct Name { pub x: u8 }
    pub fn f() -> u8 {
        for (Name) in [7u8] {
            return Name;
        }
        0
    }
}
mod n {
    pub struct Name { pub y: u8 }
    pub fn g() -> u8 { let v = Name { y: 2 }; v.y }
}
trait Tr { fn t(&self) -> u8; }
impl Tr for (m::Name) { fn t(&self) -> u8 { self.x } }
fn main() { println!("{} {} {}", m::f(), n::g(), m::Name { x: 4 }.t()); }
