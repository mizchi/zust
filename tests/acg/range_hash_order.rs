// A range hashed by its fields: the receiver is evaluated before the state, as rustc does, and each field goes
// through Hash even where its type has a method of its own named `hash`
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

#[derive(PartialEq, Eq, Clone, Copy)]
struct P(u8);
impl P {
    fn hash(&self, _: &mut DefaultHasher) {}
}
impl Hash for P {
    fn hash<H: Hasher>(&self, s: &mut H) {
        s.write_u8(self.0)
    }
}

fn make_range() -> std::ops::Range<u8> {
    println!("range");
    0..1
}

fn main() {
    let mut h = DefaultHasher::new();
    make_range().hash({
        println!("state");
        &mut h
    });
    let mut k = DefaultHasher::new();
    (0u8..1).hash(&mut k);
    println!("{}", h.finish() == k.finish());
    let mut a = DefaultHasher::new();
    (P(1)..P(2)).hash(&mut a);
    let mut b = DefaultHasher::new();
    (P(3)..P(4)).hash(&mut b);
    println!("{}", a.finish() == b.finish());
    let mut c = DefaultHasher::new();
    (P(1), P(2)).hash(&mut c);
    let mut d = DefaultHasher::new();
    (P(3), P(4)).hash(&mut d);
    println!("{}", c.finish() == d.finish());
    P(0).hash(&mut c);
}
