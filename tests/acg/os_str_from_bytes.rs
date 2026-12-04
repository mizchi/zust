// std::os::unix::ffi::OsStrExt's `from_bytes`, by the type and by the trait (socket2's `Path::new::<OsStr>(
// OsStrExt::from_bytes(bytes))`); a program's own `from_bytes` is its own.
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

struct Packet(Vec<u8>);
impl Packet {
    fn from_bytes(b: &[u8]) -> Packet {
        Packet(b.iter().rev().copied().collect())
    }
}

fn main() {
    let b: &[u8] = b"/tmp/x";
    let o = OsStr::from_bytes(b);
    println!("{:?} {:?}", o, o.as_bytes().len());
    let p = Path::new::<OsStr>(o);
    println!("{}", p.display());
    let q = Path::new(OsStr::from_bytes(b"/q"));
    println!("{}", q.display());
    let p = Path::new::<OsStr>(OsStrExt::from_bytes(b));
    println!("{}", p.display());
    let o: &OsStr = OsStrExt::from_bytes(b"abc");
    println!("{:?} {}", o, OsStr::from_bytes(b"zz").len());
    println!("{:?}", Packet::from_bytes(b"abc").0);
}
