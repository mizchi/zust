// A blanket impl's method whose bounds do not hold of a struct that derefs to a slice (`Cow<[u8]>`): the slice's own
// method, as rustc's probe goes on to what the struct derefs to (object's goff `self.data.len()` beside
// `impl<T: Read + Seek> ReadCacheOps for T { fn len(&mut self) }`)
use std::borrow::Cow;
use std::io::{Cursor, Read, Seek, SeekFrom};

trait ReadCacheOps {
    fn len(&mut self) -> Result<u64, ()>;
}

impl<T: Read + Seek> ReadCacheOps for T {
    fn len(&mut self) -> Result<u64, ()> {
        self.seek(SeekFrom::End(0)).map_err(|_| ())
    }
}

struct It<'data> {
    data: Cow<'data, [u8]>,
    offset: usize,
}

impl<'data> It<'data> {
    fn next(&mut self) -> Option<u8> {
        if self.offset >= self.data.len() {
            return None;
        }
        self.offset += 1;
        Some(self.data[self.offset - 1])
    }
}

fn rem<'d>(d: &'d [u8]) -> usize {
    let data: Cow<'d, [u8]> = Cow::Borrowed(d);
    data.len() % 4
}

fn main() {
    let bytes = [7u8, 8, 9];
    let mut it = It { data: Cow::Borrowed(&bytes[..]), offset: 0 };
    let mut sum = 0u32;
    while let Some(b) = it.next() {
        sum += b as u32;
    }
    let owned: Cow<[u8]> = Cow::Owned(vec![1, 2, 3, 4, 5]);
    let mut c = Cursor::new(vec![0u8; 6]);
    println!("{} {} {} {:?}", sum, rem(&bytes), owned.len(), c.len());
}
