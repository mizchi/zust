// std's `impl<W: Write> Write for BufWriter<W>` (write!, write_all, flush, into_inner over a Vec<u8>, and the Vec's
// element type from the `W: Write` bound), a `Box<dyn Write>` as its writer (`impl Write for Box<W>`), the traits of
// `use std::io::{self, prelude::*}`, a `write!` into a
// `Vec::new()` that only `impl Write for Vec<u8>` gives the elements of, and a BTreeMap / BTreeSet of PathBuf keys
// looked up by a `&Path` (`Borrow<Path>`)
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, prelude::*};
use std::path::{Path, PathBuf};

fn emit<W: Write>(w: &mut W, n: u32) -> io::Result<()> {
    writeln!(w, "n={}", n)
}

fn main() {
    let mut w = io::BufWriter::new(Vec::new());
    write!(w, "{}-{}", 1, 'b').unwrap();
    w.write_all(b"ab").unwrap();
    emit(&mut w, 3).unwrap();
    w.flush().unwrap();
    println!("{:?} {}", String::from_utf8(w.into_inner().unwrap()).unwrap(), io::BufWriter::with_capacity(5, Vec::new()).capacity());

    let mut v = Vec::new();
    v.write_all(b"xy").unwrap();
    writeln!(v, "{}", 2).unwrap();
    let mut only_written = Vec::new();
    write!(only_written, "{}", 7).unwrap();
    println!("{:?} {:?}", v, only_written);

    let boxed: Box<dyn Write> = Box::new(io::stdout());
    let mut bw = io::BufWriter::new(boxed);
    writeln!(bw, "boxed {}", 4).unwrap();
    bw.write_all(b"bytes\n").unwrap();
    bw.flush().unwrap();

    let mut m: BTreeMap<PathBuf, u8> = BTreeMap::new();
    m.insert(PathBuf::from("/a/b"), 5);
    let mut s = BTreeSet::new();
    s.insert(PathBuf::from("/c"));
    println!("{:?} {} {}", m.get(Path::new("/a/b")), m.contains_key(Path::new("/x")), s.contains(Path::new("/c")));
    println!("{:?} {}", m.remove(Path::new("/a/b")), m.len());
}
