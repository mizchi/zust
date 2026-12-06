use std::cmp::Ordering;

struct Small(u8);
struct Large(u16);
impl PartialEq<Large> for Small {
    fn eq(&self, other: &Large) -> bool { self.0 as u16 == other.0 }
}
impl PartialOrd<Large> for Small {
    fn partial_cmp(&self, other: &Large) -> Option<Ordering> {
        (self.0 as u16).partial_cmp(&other.0)
    }
}
fn main() {
    let a = [b'A'].iter().map(|c| c.to_ascii_lowercase());
    let b = [b'B'].iter().map(|c| c.to_ascii_lowercase());
    println!("{:?}", a.partial_cmp(b));
    println!("{:?}", std::iter::once(f64::NAN).partial_cmp([1.0]));
    println!("{:?}", vec![Small(7)].into_iter().partial_cmp(vec![Large(7), Large(9)]));
}
