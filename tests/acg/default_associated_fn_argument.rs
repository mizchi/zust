trait ReadData {}

impl ReadData for &[u8] {}

trait Header: Sized {
    fn new() -> Self;

    fn parse<R: ReadData>(_: R, offset: &mut u64) -> Result<(Self, u64), ()> {
        *offset += 1;
        Ok((Self::new(), *offset))
    }
}

struct FileHeader;

impl Header for FileHeader {
    fn new() -> Self {
        FileHeader
    }
}

fn read<H: Header, R: ReadData>(data: R, start: u32) -> Result<u64, ()> {
    let mut offset = start.into();
    let (_, end) = H::parse(data, &mut offset)?;
    Ok(end)
}

trait HeaderWithOffset<Offset> {
    fn header_size(_: &mut Offset) -> usize {
        9
    }
}

impl HeaderWithOffset<u64> for FileHeader {}

fn size<H: HeaderWithOffset<u64>>(start: u32) -> usize {
    let mut offset = start.into();
    H::header_size(&mut offset)
}

fn main() {
    assert_eq!(read::<FileHeader, _>(&[1u8][..], 23), Ok(24));
    assert_eq!(size::<FileHeader>(42), 9);
}
