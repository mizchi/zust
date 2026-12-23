use std::fmt;
struct Point(i32, i32);
impl fmt::Display for Vec<Point> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, "{}", self.len()) }
}
fn main() {}
