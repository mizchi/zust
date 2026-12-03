struct NoClone(u8);
impl NoClone {
    fn clone(&self) -> NoClone {
        NoClone(self.0)
    }
}
fn conv<T: From<&'static [NoClone]>>() {}
fn main() {
    conv::<Vec<NoClone>>();
}
