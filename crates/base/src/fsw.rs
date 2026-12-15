//! Writing cache files in place of the last build's.
//!
//! On ext4 (`auto_da_alloc`, on by default) a write over a file that has data (truncating it, or renaming another file
//! onto it) makes that call wait until the new data is on its way to the disk: 10 to 30 ms a file on a busy disk, at
//! the end of every build. A new file, written after the old one is removed, goes to the disk later, as any new file.

use std::path::Path;

/// `std::fs::write`, of a new file: the old one is removed first. A reader sees the old file, none, or the new one
/// (partly, while it is written: as with `std::fs::write`).
pub fn write<P: AsRef<Path>, B: AsRef<[u8]>>(path: P, bytes: B) -> std::io::Result<()> {
    let path = path.as_ref();
    let _ = std::fs::remove_file(path);
    std::fs::write(path, bytes.as_ref())
}

/// Writes `bytes` to `tmp`, then moves it to `path`: a reader sees the old file, none, or the whole new one. On an
/// error `tmp` is removed.
pub fn replace<T: AsRef<Path>, P: AsRef<Path>, B: AsRef<[u8]>>(tmp: T, path: P, bytes: B) -> std::io::Result<()> {
    let (tmp, path) = (tmp.as_ref(), path.as_ref());
    let r = write(tmp, bytes).and_then(|()| {
        let _ = std::fs::remove_file(path);
        std::fs::rename(tmp, path)
    });
    if r.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    r
}

#[cfg(test)]
mod tests {
    #[test]
    fn writes_over_old_files_and_links() {
        let d = std::env::temp_dir().join(format!("zust-fsw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (a, b, t) = (d.join("a"), d.join("b"), d.join("a.tmp"));
        super::write(&a, b"first").unwrap();
        super::write(&a, b"second").unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), b"second");
        // (a hard link to the old file keeps its data: the new file is another one)
        std::fs::hard_link(&a, &b).unwrap();
        super::replace(&t, &a, b"third").unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), b"third");
        assert_eq!(std::fs::read(&b).unwrap(), b"second");
        assert!(!t.exists());
        // (a temporary file that cannot be written: the old file stays)
        assert!(super::replace(&d.join("no/such/dir"), &a, b"fourth").is_err());
        assert_eq!(std::fs::read(&a).unwrap(), b"third");
        let _ = std::fs::remove_dir_all(&d);
    }
}
