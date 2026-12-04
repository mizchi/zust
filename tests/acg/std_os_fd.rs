use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
fn raw_of<T: AsFd>(t: &T) -> RawFd {
    t.as_fd().as_raw_fd()
}
fn show(b: BorrowedFd<'_>) -> bool {
    b.as_raw_fd() >= 3
}
fn main() {
    let path = std::env::temp_dir().join(format!("zust_std_os_fd_{}", std::process::id()));
    let mut f = File::create(&path).unwrap();
    f.write_all(b"hello fd").unwrap();
    let raw = f.as_raw_fd();
    println!("{}", raw_of(&f) == raw);
    let owned: OwnedFd = f.into();
    println!("{} {}", owned.as_raw_fd() == raw, show(owned.as_fd()));
    let dup = owned.try_clone().unwrap();
    println!("{}", dup.as_raw_fd() != owned.as_raw_fd());
    let b = owned.as_fd();
    let c = b;
    println!("{} {}", b.as_raw_fd() == c.as_raw_fd(), raw_of(&b) == raw);
    let again = c.try_clone_to_owned().unwrap();
    println!("{}", again.as_raw_fd() != raw);
    drop(owned);
    let n = dup.into_raw_fd();
    let o2 = unsafe { OwnedFd::from_raw_fd(n) };
    let mut back = File::from(o2);
    back.seek(SeekFrom::Start(0)).unwrap();
    drop(back);
    let mut r = File::open(&path).unwrap();
    let mut s = String::new();
    r.read_to_string(&mut s).unwrap();
    println!("{s}");
    let bb = unsafe { BorrowedFd::borrow_raw(r.as_raw_fd()) };
    println!("{}", bb.as_raw_fd() == r.as_fd().as_raw_fd());
    let boxed: Box<File> = Box::new(r);
    println!("{}", raw_of(&boxed) == raw_of(&&*boxed));
    let dbg = format!("{:?}", again);
    println!("{}", dbg.starts_with("OwnedFd { fd: "));
    std::fs::remove_file(&path).unwrap();
}
