// A place reached through `unsafe { v.get_unchecked_mut(i) }` on a `Vec` has its field types known when the place is
// assigned, as with `&mut v[i]`: slotmap 1.1.1's `slot.version = slot.version.wrapping_add(1)` (#2291)
struct Slot { version: u32, next: u64 }
fn bump(slots: &mut Vec<Slot>, idx: usize) -> u32 {
    let slot = unsafe { slots.get_unchecked_mut(idx) };
    slot.version = slot.version.wrapping_add(1);
    slot.next = slot.next.wrapping_sub(1);
    slot.version
}
fn read(slots: &Vec<Slot>, idx: usize) -> u64 {
    let slot = unsafe { slots.get_unchecked(idx) };
    slot.next.wrapping_add(2)
}
fn first_two(slots: &mut Vec<Slot>) -> u32 {
    let two = unsafe { slots.get_unchecked_mut(0..2) };
    two[1].version = two[1].version.wrapping_mul(3);
    two[0].version + two[1].version
}
fn main() {
    let mut v = vec![Slot { version: u32::MAX, next: 0 }, Slot { version: 5, next: 1 }];
    println!("{} {}", bump(&mut v, 0), read(&v, 0));
    println!("{}", first_two(&mut v));
}
