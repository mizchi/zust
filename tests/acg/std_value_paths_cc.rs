// std shapes cc uses: a slice's split_inclusive, Command::get_args, a shared str as a path,
// std trait / str / Box fns by their paths as values, OsStrExt::as_bytes by the trait's path
use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

fn main() {
    let buffer = b"ab\ncd\nef".to_vec();
    for line in buffer[..].split_inclusive(|&b| b == b'\n') {
        println!("{:?}", line);
    }
    let v = [1, 2, 0, 3, 0];
    let back: Vec<&[i32]> = v.split_inclusive(|x| *x == 0).rev().collect();
    println!("{:?} {}", back, [0u8; 0].split_inclusive(|_| true).count());

    let flags: Vec<Arc<str>> = vec!["-O".into(), "-g".into()];
    let mut cmd = Command::new("cc");
    cmd.arg("-c").args(flags.iter().map(core::ops::Deref::deref));
    let all: Vec<&OsStr> = std::iter::once(cmd.get_program()).chain(cmd.get_args()).collect();
    println!("{:?} {}", all, cmd.get_args().len());
    let names: Vec<&str> = flags.iter().map(std::ops::Deref::deref).collect();
    println!("{:?}", names);

    let lib: Arc<OsStr> = Arc::from(OsStr::new("/usr/lib:/lib"));
    for p in std::env::split_paths(&lib) {
        println!("{}", p.display());
    }

    let parts: Result<Vec<u32>, _> = "10.13".split('.').map(str::parse::<u32>).collect();
    let bad: Result<Vec<u32>, _> = "10.x".split('.').map(str::parse::<u32>).collect();
    println!("{:?} {}", parts, bad.is_err());
    let boxed: Box<[Box<OsStr>]> = std::iter::once(OsStr::new("cc")).chain([OsStr::new("-c")]).map(Box::from).collect();
    println!("{:?}", boxed);

    let mut list = Vec::new();
    list.extend_from_slice(std::os::unix::ffi::OsStrExt::as_bytes(Path::new("x.o").as_os_str()));
    println!("{:?}", list);
}
