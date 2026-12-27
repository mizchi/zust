use std::ops::{Deref, DerefMut};
struct Inner {
    values: Vec<u32>,
}
struct Slot {
    inner: Inner,
    writes: u32,
    own: Vec<u32>,
}
impl Deref for Slot {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.inner
    }
}
impl DerefMut for Slot {
    fn deref_mut(&mut self) -> &mut Inner {
        self.writes += 1;
        &mut self.inner
    }
}
fn add(slot: &mut Slot) {
    slot.values.push(2);
}
fn main() {
    let mut slot = Slot {
        inner: Inner { values: vec![] },
        writes: 0,
        own: vec![],
    };
    slot.values.push(1);
    add(&mut slot);
    slot.own.push(3);
    println!("{:?} {} {:?}", slot.values, slot.writes, slot.own);
}
