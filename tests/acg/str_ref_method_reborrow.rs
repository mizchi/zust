trait Stream {
    fn peek_slice(&self, n: usize) -> &str;
    fn take_slice(&mut self, n: usize) -> &str;
}
impl Stream for &str {
    fn peek_slice(&self, n: usize) -> &str {
        &self[..n]
    }
    fn take_slice(&mut self, n: usize) -> &str {
        self.peek_slice(n)
    }
}
fn main() {
    let mut input = "text";
    assert_eq!(input.take_slice(2), "te");
    assert_eq!(Stream::peek_slice(&mut input, 3), "tex");
}
