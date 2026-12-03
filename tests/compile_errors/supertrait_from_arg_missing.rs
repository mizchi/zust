// A supertrait written with an argument (`trait UInt: From<u8>`) that the impl's own type lacks: Y has the impl, X
// none (E0277), while u16's is std's
#[derive(Clone, Copy)]
struct X(u8);
#[derive(Clone, Copy)]
struct Y(u8);
impl From<u8> for Y {
    fn from(v: u8) -> Y {
        Y(v)
    }
}
trait UInt: Copy + From<u8> {}
impl UInt for u16 {}
impl UInt for Y {}
impl UInt for X {}
fn main() {
    println!("{} {}", X(1).0, Y::from(2).0);
}
