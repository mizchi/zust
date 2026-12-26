// A reference to a struct whose unsized tail is a trait object, as one with a shorter object lifetime (tar's
// `EntriesFields { archive: self, .. }`, `self: &'a Archive<dyn Read + '_>` into `&'a Archive<dyn Read + 'a>`): an
// unsizing coercion, which may shorten the object's lifetime though the struct is invariant in it (a RefCell's).
// "lifetime may not live long enough (`'a` must outlive `'_`)" before.
use std::cell::{Cell, RefCell};
use std::io::Read;
use std::marker;

pub struct Archive<R: ?Sized + Read> {
    inner: ArchiveInner<R>,
}
pub struct ArchiveInner<R: ?Sized> {
    pos: Cell<u64>,
    obj: RefCell<R>,
}
pub struct Entries<'a, R: 'a + Read> {
    fields: EntriesFields<'a>,
    _ignored: marker::PhantomData<&'a Archive<R>>,
}
pub trait SeekRead: Read {}
struct EntriesFields<'a> {
    archive: &'a Archive<dyn Read + 'a>,
    seekable_archive: Option<&'a Archive<dyn SeekRead + 'a>>,
    next: u64,
}

impl<R: Read> Archive<R> {
    pub fn new(obj: R) -> Archive<R> {
        Archive { inner: ArchiveInner { pos: Cell::new(0), obj: RefCell::new(obj) } }
    }
    pub fn entries(&mut self) -> std::io::Result<Entries<'_, R>> {
        let me: &mut Archive<dyn Read> = self;
        me._entries(None).map(|fields| Entries { fields, _ignored: marker::PhantomData })
    }
    pub fn unpack<P: AsRef<str>>(&mut self, dst: P) -> std::io::Result<usize> {
        let me: &mut Archive<dyn Read> = self;
        me._unpack(dst.as_ref())
    }
}

impl Archive<dyn Read + '_> {
    fn _entries<'a>(&'a self, seekable_archive: Option<&'a Archive<dyn SeekRead + 'a>>) -> std::io::Result<EntriesFields<'a>> {
        Ok(EntriesFields { archive: self, seekable_archive, next: 0 })
    }
    fn _unpack(&mut self, dst: &str) -> std::io::Result<usize> {
        let mut n = 0;
        for e in self._entries(None)? {
            n += e?;
        }
        Ok(n + dst.len())
    }
}

impl<'a> Iterator for EntriesFields<'a> {
    type Item = std::io::Result<usize>;
    fn next(&mut self) -> Option<std::io::Result<usize>> {
        if self.next > 0 { return None; }
        self.next += 1;
        let mut buf = Vec::new();
        let r = (&self.archive.inner.obj).borrow_mut().read_to_end(&mut buf);
        self.archive.inner.pos.set(buf.len() as u64);
        let _ = self.seekable_archive.is_some();
        Some(r)
    }
}
impl<'a, R: Read> Iterator for Entries<'a, R> {
    type Item = std::io::Result<usize>;
    fn next(&mut self) -> Option<std::io::Result<usize>> { self.fields.next() }
}

fn main() {
    let data = [1u8, 2, 3];
    let mut a = Archive::new(&data[..]);
    println!("{:?} {}", a.unpack("xy").unwrap(), a.inner.pos.get());
    let mut b = Archive::new(&data[..2]);
    println!("{:?}", b.entries().unwrap().map(|x| x.unwrap()).collect::<Vec<_>>());
}
