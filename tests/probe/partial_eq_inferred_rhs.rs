#[derive(Debug)]
struct Left;
impl PartialEq<u8> for Left {
    fn eq(&self, rhs: &u8) -> bool { *rhs == 200 }
}
fn left() -> Left { Left }
fn id<T>(value: T) -> T { value }

trait Marker {}
impl Marker for i32 {}
struct Choice;
impl<T: Marker> PartialEq<T> for Choice {
    fn eq(&self, _: &T) -> bool { false }
}
impl PartialEq<u8> for Choice {
    fn eq(&self, _: &u8) -> bool { true }
}

struct Receiver;
struct Arg<T>(T);
impl<T> PartialEq<Arg<T>> for &Receiver {
    fn eq(&self, _: &Arg<T>) -> bool { false }
}
impl PartialEq<Arg<()>> for Receiver {
    fn eq(&self, _: &Arg<()>) -> bool { true }
}

fn main() {
    println!("{} {}", &Receiver == Arg(()), Receiver == Arg(()));
    println!("{} {}", Choice == id(1), Choice == id(1u8));
    assert_eq!(left(), id(200));
    println!("{} {}", left() == id(200), left() != id(10));
}
