struct DropCheck;
impl Drop for DropCheck {
    fn drop(&mut self) {
        panic!("uninitialized local was dropped");
    }
}
fn accept(_: &DropCheck) {}
fn early_return() -> u8 {
    let value: DropCheck = return 17;
    accept(&value);
    0
}
fn main() {
    assert_eq!(early_return(), 17);
}
