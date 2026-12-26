// A struct literal of a generic struct bound in a generic body: its field's method is the bound's, avif-serialize's
// `let b = Writer { out: &mut *self.out }; b.out.reserve(len)?;` with `B: WriterBackend`, whose error `?` passes on
pub struct OOM;
pub trait WriterBackend {
    type Error;
    fn reserve(&mut self, size: usize) -> Result<(), Self::Error>;
}
impl WriterBackend for Vec<u8> {
    type Error = OOM;
    fn reserve(&mut self, size: usize) -> Result<(), Self::Error> {
        self.try_reserve(size).map_err(|_| OOM)
    }
}
pub struct Writer<'w, B> { out: &'w mut B }
impl<B: WriterBackend> Writer<'_, B> {
    pub fn basic_box(&mut self, len: usize) -> Result<Writer<'_, B>, B::Error> {
        let b = Writer { out: &mut *self.out };
        b.out.reserve(len)?;
        Ok(b)
    }
}
fn main() {
    let mut v: Vec<u8> = Vec::new();
    let mut w = Writer { out: &mut v };
    let ok = w.basic_box(8).is_ok();
    println!("{} {}", ok, v.capacity() >= 8);
}
