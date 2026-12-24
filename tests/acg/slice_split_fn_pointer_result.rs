// A slice's `split` with a fn item, returned as a `Split<'e, u8, fn(&u8) -> bool>` (tar's `a.split(is_newline)` in
// pax.rs): the fn pointer type's `&u8` is a region the type binds, not the receiver's borrow 'e. "mismatched types:
// one type is more general than the other (E0308)" before.
fn is_newline(a: &u8) -> bool {
    *a == b'\n'
}
fn mk2<'e>(a: &'e [u8]) -> std::slice::Split<'e, u8, fn(&u8) -> bool> {
    a.split(is_newline)
}
fn mk3(a: &[u8]) -> std::slice::Split<'_, u8, fn(&u8) -> bool> {
    a.split(is_newline)
}
fn main() {
    println!("{} {}", mk3(b"a\nb\nc").count(), mk2(b"x\ny").count());
}
