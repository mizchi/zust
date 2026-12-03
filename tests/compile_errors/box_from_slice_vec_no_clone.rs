struct NoClone(u8);
fn conv<T: From<&'static [Vec<NoClone>]>>() {}
fn main() {
    conv::<Box<[Vec<NoClone>]>>();
}
