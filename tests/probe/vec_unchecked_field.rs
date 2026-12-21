struct Slot {
    version: u32,
}
fn bump(slots: &mut Vec<Slot>, idx: usize) -> u32 {
    let slot = unsafe { slots.get_unchecked_mut(idx) };
    slot.version = slot.version.wrapping_add(1);
    slot.version
}
fn main() {
    let mut v = vec![Slot { version: u32::MAX }];
    println!("{}", bump(&mut v, 0));
    let x = unsafe { v.get_unchecked(0) };
    println!("{}", x.version.wrapping_add(2));
}
