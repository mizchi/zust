use std::io::{IoSlice, IoSliceMut, Read, Write};

struct Writer(Vec<u8>);
impl Write for Writer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

struct Reader(usize);
impl Read for Reader {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        self.0 += 1;
        if bytes.is_empty() { return Ok(0); }
        bytes[0] = 9;
        Ok(1)
    }
}

fn first(bytes: &[u8]) -> u8 { bytes[0] }
fn set_first(bytes: &mut [u8]) { bytes[0] = 7; }
fn show(bytes: &[u8]) -> Vec<u8> { bytes.to_vec() }

fn main() {
    let prefix = IoSlice::new(b"ab");
    let empty = IoSlice::new(b"");
    let bufs = [empty, prefix, IoSlice::new(b"cde")];
    println!("{} {} {}", first(&prefix), empty.is_empty(), std::mem::size_of::<IoSlice<'_>>());
    let mut output = Vec::new();
    let count = Write::write_vectored(&mut output, &bufs).unwrap();
    println!("{} {:?}", count, output);
    let mut writer = Writer(Vec::new());
    let count = writer.write_vectored(&bufs).unwrap();
    let empty_count = writer.write_vectored(&[]).unwrap();
    println!("{} {:?} {}", count, writer.0, empty_count);

    let mut head = [0u8; 2];
    let mut tail = [0u8; 4];
    let mut unused = [];
    let mut bufs = [IoSliceMut::new(&mut unused), IoSliceMut::new(&mut head), IoSliceMut::new(&mut tail)];
    set_first(&mut bufs[2]);
    let mut input: &[u8] = b"abc";
    let count = Read::read_vectored(&mut input, &mut bufs).unwrap();
    println!("{} {} {:?} {:?}", count, input.len(), show(&bufs[1]), show(&bufs[2]));
    let mut reader = Reader(0);
    let count = reader.read_vectored(&mut bufs).unwrap();
    let empty_count = reader.read_vectored(&mut []).unwrap();
    println!("{} {:?} {:?} {} {}", count, show(&bufs[1]), show(&bufs[2]), empty_count, reader.0);
}
