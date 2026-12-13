trait Cursor {
    fn next(&mut self) -> Option<u16>;
}
impl Cursor for Vec<u16> {
    fn next(&mut self) -> Option<u16> { panic!("not an iterator") }
}
fn main() {
    let mut dst = vec![1u16];
    dst.extend(vec![2u16, 3u16]);
    dst.extend(4u16..6u16);
    assert_eq!(dst.as_slice(), &[1u16, 2u16, 3u16, 4u16, 5u16]);
}
