struct Input<'a>(&'a [u8]);
struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}
impl<'a> Reader<'a> {
    fn read(&mut self, count: usize) -> Result<Input<'a>, u8> {
        let start = self.pos;
        self.pos += count;
        Ok(Input(&self.bytes[start..self.pos]))
    }

    fn partial<F, R, E>(&mut self, f: F) -> Result<(Input<'a>, R), E>
    where
        F: FnOnce(&mut Reader<'a>) -> Result<R, E>,
    {
        let start = self.pos;
        let result = f(self)?;
        Ok((Input(&self.bytes[start..self.pos]), result))
    }
}
fn read_limited<'a>(reader: &mut Reader<'a>, count: usize) -> Result<Input<'a>, u8> {
    reader.read(count)
}
fn parse<'a>(reader: &mut Reader<'a>, count: usize) -> Result<(Input<'a>, Input<'a>), u8> {
    let (all, part) = reader.partial(|inner| {
        read_limited(inner, count)
    })?;
    Ok((all, part))
}
fn main() {
    let bytes = [4u8, 7, 9];
    let mut reader = Reader { bytes: &bytes, pos: 0 };
    let (all, part) = parse(&mut reader, 2).unwrap();
    println!("{:?} {:?} {}", all.0, part.0, reader.pos);
}
