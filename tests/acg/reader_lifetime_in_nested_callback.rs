pub trait Reader<'r> {
    fn slice(&mut self) -> &'r [u8];
}

pub trait Decode<'a>: Sized {
    fn decode<R: Reader<'a>>(reader: &mut R) -> Self;
}

pub struct SliceReader<'a>(&'a [u8]);

impl<'a> Reader<'a> for SliceReader<'a> {
    fn slice(&mut self) -> &'a [u8] {
        self.0
    }
}

pub struct BitStringRef<'a>(&'a [u8]);

impl<'a> Decode<'a> for BitStringRef<'a> {
    fn decode<R: Reader<'a>>(reader: &mut R) -> Self {
        BitStringRef(reader.slice())
    }
}

fn read_value<R, T, F: FnOnce(&mut R) -> T>(reader: &mut R, f: F) -> T {
    let nested = |r: &mut R| f(r);
    nested(reader)
}

fn decode_explicit<'a, R: Reader<'a>, T: Decode<'a>>(reader: &mut R) -> T {
    read_value(reader, |reader| T::decode(reader))
}

fn main() {
    let data = [3u8, 1, 2];
    let mut reader = SliceReader(&data);
    let bits: BitStringRef<'_> = decode_explicit(&mut reader);
    println!("{:?}", bits.0);
}
