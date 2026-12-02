// A `&mut self` method of a slice through a `&[T]` (E0596)
fn main() {
    let v = [1u8, 2, 3];
    let s: &[u8] = &v;
    let _ = s.split_at_mut_checked(1);
}
