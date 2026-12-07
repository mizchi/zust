struct Reader<'a> { bytes: &'a [u8], pos: usize }
impl<'a> Reader<'a> {
    fn take(&mut self) -> Result<&'a [u8], u8> {
        self.pos = self.bytes.len();
        Ok(self.bytes)
    }
    fn at_end(&self) -> bool { self.pos == self.bytes.len() }
}
struct Input<'a>(&'a [u8]);
impl<'a> Input<'a> {
    fn read_all<F, R, E>(&self, error: E, read: F) -> Result<R, E>
    where F: FnOnce(&mut Reader<'a>) -> Result<R, E>,
    {
        let mut input = Reader { bytes: self.0, pos: 0 };
        let result = read(&mut input)?;
        if input.at_end() { Ok(result) } else { Err(error) }
    }
}
fn main() {
    let data = [1u8, 2, 3];
    let value = Input(&data).read_all(4u8, Reader::take).unwrap();
    println!("{:?}", value);
}
