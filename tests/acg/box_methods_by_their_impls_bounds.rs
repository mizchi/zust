// (a Box of a type without io::Write: its own method through the deref, not the prelude's `impl<W: Write + ?Sized>
// Write for Box<W>`, quinn-proto's `stream.write(source, limit)` of a `&mut Box<Send>`)
use std::collections::HashMap;
use std::io::{self, Write};

pub trait BytesSource {
    fn pop_chunk(&mut self, limit: usize) -> (u8, usize);
}
pub struct ByteSlice<'a> {
    data: &'a [u8],
}
impl BytesSource for ByteSlice<'_> {
    fn pop_chunk(&mut self, limit: usize) -> (u8, usize) {
        (self.data.len() as u8, limit)
    }
}
pub struct Send {
    max_data: u64,
}
impl Send {
    fn write<S: BytesSource>(&mut self, source: &mut S, limit: u64) -> Result<usize, ()> {
        let (b, n) = source.pop_chunk(limit as usize);
        Ok(b as usize + n + self.max_data as usize)
    }
}
fn get_or_insert_send(max_data: u64) -> impl Fn(&mut Option<Box<Send>>) -> &mut Box<Send> {
    move |opt| opt.get_or_insert_with(|| Box::new(Send { max_data }))
}
fn write_source<B: BytesSource>(send: &mut HashMap<u32, Option<Box<Send>>>, source: &mut B) -> Result<usize, ()> {
    let stream = send.get_mut(&1).map(get_or_insert_send(5)).ok_or(())?;
    stream.write(source, 3)
}
fn emit<W: Write>(o: &mut W) -> io::Result<usize> {
    o.write(b"x")
}
fn main() {
    let mut send = HashMap::new();
    send.insert(1, None);
    println!("{:?}", write_source(&mut send, &mut ByteSlice { data: b"ab" }));
    let mut boxed: Box<dyn Write> = Box::new(io::sink());
    println!("{:?}", emit(&mut boxed).ok());
    let mut bw = io::BufWriter::new(boxed);
    println!("{:?}", bw.write(b"yz").ok());
}
