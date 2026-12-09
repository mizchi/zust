// A type of the program named OsStrExt keeps its own associated functions: `OsStrExt::as_bytes` /
// `OsStrExt::from_bytes` are its, not std::os::unix::ffi::OsStrExt's
struct OsStrExt;
impl OsStrExt {
    fn as_bytes(s: &str) -> usize {
        s.len()
    }
    fn from_bytes(b: &[u8]) -> bool {
        b.is_empty()
    }
}

fn main() {
    println!("{} {}", OsStrExt::as_bytes("abc"), OsStrExt::from_bytes(b""));
}
