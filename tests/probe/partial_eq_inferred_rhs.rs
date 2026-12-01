#[derive(Debug)]
struct Left;
impl PartialEq<u8> for Left {
    fn eq(&self, rhs: &u8) -> bool { *rhs == 200 }
}
fn left() -> Left { Left }
fn id<T>(value: T) -> T { value }

fn main() {
    assert_eq!(left(), id(200));
    println!("{} {}", left() == id(200), left() != id(10));
}
