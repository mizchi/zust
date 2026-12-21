use std::ops::Index;
struct Position(u16, u16);
impl From<(u16, u16)> for Position {
    fn from((x, y): (u16, u16)) -> Self {
        Position(x, y)
    }
}
struct Buffer([u32; 4]);
impl<P: Into<Position>> Index<P> for Buffer {
    type Output = u32;
    fn index(&self, p: P) -> &u32 {
        let p = p.into();
        &self.0[(p.1 * 2 + p.0) as usize]
    }
}
fn main() {
    let b = Buffer([1, 2, 3, 4]);
    println!("{}", b[(0, 1)]);
}
