trait Parser<I, O, E> {
    fn parse_next(&mut self, input: &mut I) -> Result<O, E>;
}
impl<I, O, E, F: FnMut(&mut I) -> Result<O, E>> Parser<I, O, E> for F {
    fn parse_next(&mut self, input: &mut I) -> Result<O, E> {
        self(input)
    }
}
trait Output {
    fn unit() -> Self;
}
impl Output for i32 {
    fn unit() -> Self {
        37
    }
}
impl Output for () {
    fn unit() -> Self {}
}
fn signature<T: Output>(_: &mut &[u8]) -> Result<T, ()> {
    Ok(T::unit())
}
fn parse(mut bytes: &[u8]) -> Result<i32, u8> {
    signature.parse_next(&mut bytes).map_err(|()| 2u8)
}
fn validate(mut bytes: &[u8]) -> Result<(), ()> {
    signature.parse_next(&mut bytes)
}
fn main() {
    println!("{:?} {:?}", parse(b"data"), validate(b"data"));
}
