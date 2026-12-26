// A `<&mut [T; N]>::try_from` of a subslice, a program's trait for `[u8]` with default methods through a
// `Cow<[u8]>`'s Deref, `use std::path::is_separator` / `use std::process::id` and the fn as a value,
// `core::hint::assert_unchecked` in a module, a buffer read into through a `BufReader<&mut File>` then
// reborrowed, and Read's / Write's default methods of a program's type through a `&mut` of it.
use std::borrow::Cow;
use std::fs::File;
use std::io::{BufReader, Read, Write};

// (blake3: a `&mut [u8; N]` of a subslice, by TryFrom)
fn fill(out: &mut [u8]) {
    let first = <&mut [u8; 4]>::try_from(&mut out[..4]).unwrap();
    first[0] = 7;
    let second: &mut [u8; 4] = (&mut out[4..8]).try_into().unwrap();
    second[2] = 9;
}

// (globset: bstr's ByteSlice, implemented for [u8], whose default methods a `Cow<[u8]>` reaches through Deref)
mod ext {
    pub trait ByteSlice {
        fn as_bytes(&self) -> &[u8];
        fn rfind_byte(&self, b: u8) -> Option<usize> {
            self.as_bytes().iter().rposition(|&x| x == b)
        }
        fn as_bstr(&self) -> &[u8] {
            self.as_bytes()
        }
    }
    impl ByteSlice for [u8] {
        fn as_bytes(&self) -> &[u8] {
            self
        }
    }
}
use ext::ByteSlice;

fn file_name_start(path: &Cow<'_, [u8]>) -> usize {
    path.rfind_byte(b'/').map(|i| i + 1).unwrap_or(0)
}

struct Candidate<'a> {
    path: Cow<'a, [u8]>,
}

// (globset: the fn imported in a module, called and passed as a value)
mod glob {
    use std::path::{is_separator, Path};
    pub fn separators(c: Option<char>) -> (bool, bool, bool) {
        let _ = Path::new("a");
        (!is_separator('\\'), c.map_or(true, is_separator), c.map(is_separator).unwrap_or(false))
    }
}

mod pid {
    use std::process::id;
    pub fn positive() -> bool {
        id() > 0
    }
}

// (rapidhash: the assertion by its path in a module)
mod util {
    pub(crate) mod hints {
        #[inline(always)]
        pub(crate) const unsafe fn assume(cond: bool) {
            debug_assert!(cond);
            core::hint::assert_unchecked(cond);
        }
    }
}

// (rapidhash: read_exact keeps the buffer out of the reader, so it can be borrowed again)
fn sum_halves(iter: &mut BufReader<&mut File>) -> std::io::Result<u32> {
    let mut buf = [0u8; 8];
    let mut slice = &mut buf[..4];
    iter.read_exact(slice)?;
    slice = &mut buf[4..];
    iter.read_exact(slice)?;
    Ok(buf.iter().map(|&b| b as u32).sum())
}

// (a `&mut W` not declared mut: W's default `write_all` / `read_exact` take it as it is, before std's impls for `&mut W`)
struct Sink(Vec<u8>);
impl Write for Sink {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
struct Fives;
impl Read for Fives {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        b[0] = 5;
        Ok(1)
    }
}
fn put(w: &mut Sink) {
    w.write_all(b"hi").unwrap();
}
fn take(r: &mut Fives) -> [u8; 2] {
    let mut b = [0u8; 2];
    r.read_exact(&mut b).unwrap();
    b
}

fn main() {
    let mut out = [0u8; 8];
    fill(&mut out);
    println!("{:?}", out);
    let p: Cow<[u8]> = Cow::Borrowed(b"a/bc");
    let v: Vec<u8> = b"x/y/z".to_vec();
    let c = Candidate { path: Cow::Owned(v.clone()) };
    println!("{} {:?} {:?} {:?}", file_name_start(&p), v.rfind_byte(b'/'), c.path.as_bstr(), b"q/r"[..].rfind_byte(b'/'));
    println!("{:?} {}", glob::separators(Some('/')), pid::positive());
    unsafe { util::hints::assume(out[0] == 7) };
    println!("assumed");
    let path = std::env::temp_dir().join(format!("zust_probe_halves_{}", std::process::id()));
    std::fs::write(&path, [1u8, 2, 3, 4, 5, 6, 7, 8]).unwrap();
    let mut file = File::open(&path).unwrap();
    let mut reader = BufReader::new(&mut file);
    println!("{}", sum_halves(&mut reader).unwrap());
    std::fs::remove_file(&path).unwrap();
    let mut sink = Sink(vec![]);
    put(&mut sink);
    println!("{:?} {:?}", sink.0, take(&mut Fives));
}
