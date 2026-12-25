trait Read {
    fn peek(&self) -> u8;
}

impl Read for &[u8] {
    fn peek(&self) -> u8 { self[0] }
}

struct Decoder<R: Read> {
    reader: R,
}

impl<R: Read> From<R> for Decoder<R> {
    fn from(reader: R) -> Self { Self { reader } }
}

struct Stream<'a, R: Read> {
    decoder: Decoder<R>,
    buf: &'a mut [u8],
}

fn first<R: Read>(reader: R, buf: &mut [u8]) -> u8 {
    let stream = Stream { decoder: reader.into(), buf };
    stream.buf[0] = stream.decoder.reader.peek();
    stream.buf[0]
}

fn main() {
    let bytes: &[u8] = b"abc";
    println!("{}", first(bytes, &mut [0]));
}
