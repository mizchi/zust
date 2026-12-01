use std::mem::ManuallyDrop;
struct NoClone(u8);
fn require_clone<T: Clone>(_: T) {}
fn main() {
    let number = ManuallyDrop::new(7u8);
    let _ = number.clone();
    require_clone(ManuallyDrop::new(NoClone(3)));
}
