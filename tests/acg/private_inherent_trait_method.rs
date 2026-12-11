mod format {
    pub struct Reader(pub Option<u8>);
    impl Reader {
        fn next(&mut self) -> Result<Option<u8>, ()> {
            Ok(self.0.take())
        }
    }
    pub fn next_local(reader: &mut Reader) -> Result<Option<u8>, ()> {
        reader.next()
    }

    impl Iterator for Reader {
        type Item = Result<u8, ()>;
        fn next(&mut self) -> Option<Self::Item> {
            self.next().transpose()
        }
    }
}
fn peek(reader: &mut format::Reader) -> Option<Result<u8, ()>> {
    reader.next()
}
fn main() {
    let mut reader = format::Reader(Some(17));
    assert_eq!(format::next_local(&mut reader), Ok(Some(17)));
    reader.0 = Some(23);
    assert_eq!(peek(&mut reader), Some(Ok(23)));
}
