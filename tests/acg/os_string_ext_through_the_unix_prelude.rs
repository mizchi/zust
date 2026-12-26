// OsStringExt and OsStrExt through `std::os::unix::prelude::*` (tar's header.rs): the glob brings the extension
// traits, so `OsString::from_vec` / `into_vec` and `OsStr::from_bytes` resolve. "no associated function named
// `from_vec` found for `OsString`" before.
#[cfg(unix)]
use std::os::unix::prelude::*;
use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

fn bytes2path(bytes: Cow<[u8]>) -> Cow<Path> {
    match bytes {
        Cow::Borrowed(bytes) => Cow::Borrowed(Path::new(OsStr::from_bytes(bytes))),
        Cow::Owned(bytes) => Cow::Owned(PathBuf::from(OsString::from_vec(bytes))),
    }
}

fn main() {
    let a = bytes2path(Cow::Borrowed(b"a/b"));
    let b = bytes2path(Cow::Owned(b"c/d".to_vec()));
    println!("{} {} {}", a.display(), b.display(), OsString::from_vec(vec![b'x']).into_vec().len());
}
