#[derive(Clone, Copy)]
enum Frame {
    Outer,
    Inner(u8),
}
#[derive(Clone)]
struct Owned(String);
struct Explicit(u8);
impl Explicit {
    fn clone(v: &Self) -> Self {
        Self(v.0 + 1)
    }
}
fn main() {
    let stack = vec![Frame::Inner(7)];
    let frame = stack.last().map_or(Frame::Outer, Frame::clone);
    if let Frame::Inner(n) = frame {
        println!("{n}");
    }
    let f: fn(&Owned) -> Owned = Owned::clone;
    let mut a = Owned(String::from("original"));
    let b = f(&a);
    a.0.push('!');
    println!("{} {}", a.0, b.0);
    let copy: fn(&Explicit) -> Explicit = Explicit::clone;
    println!("{}", copy(&Explicit(8)).0);
}
