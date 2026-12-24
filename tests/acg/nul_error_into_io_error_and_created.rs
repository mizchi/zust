// std's `From<NulError> for io::Error`: `CString::new(..)?` in a fn returning `io::Result` (filetime 0.2.30's unix
// code), and `Metadata::created`, statx's birth time (filetime's `from_creation_time`)
use std::ffi::CString;
use std::io;
use std::time::SystemTime;

fn len_of(s: &str) -> io::Result<usize> {
    let c = CString::new(s)?;
    Ok(c.as_bytes().len())
}

fn created_of(m: &std::fs::Metadata) -> Option<SystemTime> {
    m.created().ok()
}

fn main() {
    println!("{}", len_of("ab").unwrap());
    let e = len_of("a\0b").unwrap_err();
    println!("{} | {:?} | {:?}", e, e, e.kind());
    let e2: io::Error = CString::new(vec![1u8, 0]).unwrap_err().into();
    println!("{}", e2);
    let path = std::env::temp_dir().join(format!("zust-created-{}", std::process::id()));
    std::fs::write(&path, b"x").unwrap();
    let m = std::fs::metadata(&path).unwrap();
    let before = SystemTime::now();
    match created_of(&m) {
        Some(t) => println!("created before now: {}", t <= before),
        None => println!("created before now: true"),
    }
    let f = std::fs::File::open(&path).unwrap();
    let fm = f.metadata().unwrap();
    println!("same birth time: {}", fm.created().ok() == m.created().ok());
    let lm = std::fs::symlink_metadata(&path).unwrap();
    println!("same as lstat: {}", lm.created().ok() == m.created().ok());
    std::fs::remove_file(&path).unwrap();
}
