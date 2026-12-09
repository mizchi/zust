// A blanket impl's method of a name `[T]` / `str` / an array has a method of its own (object's
// `impl<T: Read + Seek> ReadCacheOps for T { fn len(&mut self) }`): `<[u8]>::len(s)`, `str::len(s)` and an array's
// `bytes.len()` (in a `const fn` of a const generic too) are std's, as rustc's probe takes them; and two borrows the
// same crate makes (archive.rs): a closure's result made of none of its captures holds nothing the closure borrows,
// and a shared reference copied out of what a shared reference points to holds what that holds, not the loan
use std::io::{Read, Seek, SeekFrom};

pub trait ReadCacheOps {
    fn len(&mut self) -> Result<u64, ()>;
}
impl<T: Read + Seek> ReadCacheOps for T {
    fn len(&mut self) -> Result<u64, ()> {
        self.seek(SeekFrom::End(0)).map_err(|_| ())
    }
}

pub trait ReadRef<'a>: Clone + Copy {
    fn len(self) -> Result<u64, ()>;
    fn read_bytes_at(self, offset: u64, size: u64) -> Result<&'a [u8], ()>;
}
impl<'a> ReadRef<'a> for &'a [u8] {
    fn len(self) -> Result<u64, ()> {
        Ok(<[u8]>::len(self) as u64)
    }
    fn read_bytes_at(self, offset: u64, size: u64) -> Result<&'a [u8], ()> {
        self.get(offset as usize..(offset + size) as usize).ok_or(())
    }
}

#[derive(Clone, Copy)]
pub struct Ebcdic<const N: usize>([u8; N]);
impl<const N: usize> Ebcdic<N> {
    pub const fn from_ascii(bytes: [u8; N]) -> Self {
        let mut out = [0; N];
        let mut i = 0;
        while i < bytes.len() {
            out[i] = bytes[i] + 0x40;
            i += 1;
        }
        Ebcdic(out)
    }
}

pub struct Member<'data> {
    pub name: &'data [u8],
    off: u64,
}
impl<'data> Member<'data> {
    fn parse<R: ReadRef<'data>>(data: R, tail: &mut u64) -> Result<Member<'data>, ()> {
        let name = data.read_bytes_at(*tail, 2)?;
        *tail += 2;
        Ok(Member { name, off: *tail })
    }
    fn data<R: ReadRef<'data>>(&self, data: R) -> Result<&'data [u8], ()> {
        data.read_bytes_at(self.off - 2, 2)
    }
}

pub struct Archive<'data, R: ReadRef<'data> = &'data [u8]> {
    data: R,
    names: &'data [u8],
    kind: u8,
}
impl<'data, R: ReadRef<'data>> Archive<'data, R> {
    fn parse(data: R) -> Result<Self, ()> {
        let len = data.len()?;
        let mut tail = 0;
        let mut file = Archive { data, names: &[], kind: 0 };
        let parse_member = |file: &Archive<'data, R>, tail: &mut u64| {
            if *tail < len { Member::parse(file.data, tail).map(Some) } else { Ok(None) }
        };
        if let Some(member) = parse_member(&file, &mut tail)? {
            if member.name == b"//" {
                file.kind = 1;
                let mut next_member = parse_member(&file, &mut tail)?;
                if let Some(member) = &next_member {
                    if member.name == b"/n" {
                        file.names = member.data(data)?;
                        next_member = parse_member(&file, &mut tail)?;
                    }
                }
                if let Some(member) = &next_member {
                    file.kind = member.name.len() as u8;
                }
            }
        }
        Ok(file)
    }
}

const SPACE: Ebcdic<1> = Ebcdic::from_ascii(*b" ");

fn main() {
    let s: &[u8] = b"hello";
    println!("{} {}", <[u8]>::len(s), str::len("abc"));
    let a = [1u8, 2, 3];
    println!("{} {:?}", a.len(), ReadRef::len(&a[..]));
    const EB: Ebcdic<3> = Ebcdic::from_ascii(*b"abc");
    println!("{:?} {:?}", SPACE.0, EB.0);
    let bytes: &[u8] = b"///nxy";
    let ar = Archive::parse(bytes).unwrap();
    println!("{} {:?}", ar.kind, ar.names);
}
