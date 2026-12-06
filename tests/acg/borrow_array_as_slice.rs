use std::borrow::Borrow;

trait Entries: Borrow<[u8]> {}
impl<const N: usize> Entries for [u8; N] {}

fn borrow_entries<V: Entries>(entries: &V) -> &[u8] {
    entries.borrow()
}

fn main() {
    let entries = [31u8, 41];
    let slice = borrow_entries(&entries);
    let direct: &[u8] = Borrow::borrow(&entries);
    println!("{:?} {}", slice, std::ptr::eq(slice, direct));
}
