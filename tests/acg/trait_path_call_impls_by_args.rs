// A path call `Contains::contains(self, x)` under `where Self: Contains<T>`, with impls for one type that differ in
// the trait's arguments (ipnet): each instance calls the impl its argument picks
pub trait Contains<T> {
    fn contains(&self, other: T) -> bool;
}
#[derive(Clone, Copy)]
pub struct V4(u32, u32);
#[derive(Clone, Copy)]
pub struct V6(u64, u64);
#[derive(Clone, Copy)]
pub enum Net { A(V4), B(V6) }
pub enum Addr { A(u32), B(u64) }
impl Net {
    pub fn contains<T>(&self, other: T) -> bool where Self: Contains<T> {
        Contains::contains(self, other)
    }
}
impl V4 {
    pub fn contains<T>(&self, other: T) -> bool where Self: Contains<T> {
        Contains::contains(self, other)
    }
}
impl V6 {
    pub fn contains<T>(&self, other: T) -> bool where Self: Contains<T> {
        Contains::contains(self, other)
    }
}
impl<'a> Contains<&'a Net> for Net {
    fn contains(&self, other: &Net) -> bool {
        match (self, other) {
            (Net::A(a), Net::A(b)) => a.contains(b),
            (Net::B(a), Net::B(b)) => a.contains(b),
            _ => false,
        }
    }
}
impl<'a> Contains<&'a Addr> for Net {
    fn contains(&self, other: &Addr) -> bool {
        match (self, other) {
            (Net::A(a), Addr::A(b)) => a.contains(b),
            (Net::B(a), Addr::B(b)) => a.contains(b),
            _ => false,
        }
    }
}
impl<'a> Contains<&'a V4> for V4 {
    fn contains(&self, other: &V4) -> bool { self.0 <= other.0 && other.1 <= self.1 }
}
impl<'a> Contains<&'a u32> for V4 {
    fn contains(&self, other: &u32) -> bool { self.0 <= *other && *other <= self.1 }
}
impl<'a> Contains<&'a V6> for V6 {
    fn contains(&self, other: &V6) -> bool { self.0 <= other.0 && other.1 <= self.1 }
}
impl<'a> Contains<&'a u64> for V6 {
    fn contains(&self, other: &u64) -> bool { self.0 <= *other && *other <= self.1 }
}
fn main() {
    let n = Net::A(V4(10, 20));
    println!("{} {} {}", n.contains(&Net::A(V4(12, 15))), n.contains(&Addr::A(11)), n.contains(&Addr::B(11)));
    println!("{} {}", Contains::<&Addr>::contains(&n, &Addr::A(11)), Contains::<&Net>::contains(&n, &Net::A(V4(12, 21))));
}
