struct Source;
impl Into<&'static [u32; 2]> for Source {
    fn into(self) -> &'static [u32; 2] { &[3, 4] }
}
impl Into<[u32; 2]> for Source {
    fn into(self) -> [u32; 2] { [1, 2] }
}
fn main() {
    let [a, b] = Source.into();
    let &[c, d] = Source.into();
    let [e, f]: &[u32; _] = Source.into();
    let [g, h]: [u32; _] = Source.into();
    assert_eq!([a, b, c, d, *e, *f, g, h], [1, 2, 3, 4, 3, 4, 1, 2]);
}
