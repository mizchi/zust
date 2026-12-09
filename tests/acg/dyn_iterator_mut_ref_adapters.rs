// By-value Iterator adapters through a `&mut dyn Iterator`: std's `impl<I: Iterator + ?Sized> Iterator for &mut I`
// takes the reference itself as Self (cc's `objs.chain(..)` and `args.filter(..)`), the object left in place
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

fn batch<'a>(objs: &mut dyn Iterator<Item = &'a Path>, extra: &'a [PathBuf]) -> Vec<&'a Path> {
    let mut objs = objs.chain(extra.iter().map(core::ops::Deref::deref)).peekable();
    let mut out = Vec::new();
    while let Some(path) = objs.next_if(|peek| out.is_empty() || peek.as_os_str().len() <= 3) {
        out.push(path);
    }
    out
}

fn kept(args: &mut dyn Iterator<Item = &OsStr>, removed: &[PathBuf]) -> Vec<String> {
    args.filter(|a| !removed.iter().any(|r| r.as_os_str() == *a)).map(|a| a.to_string_lossy().into_owned()).collect()
}

fn main() {
    let paths = [Path::new("ab"), Path::new("cdef"), Path::new("g")];
    let extra = vec![PathBuf::from("xy")];
    println!("{:?}", batch(&mut paths.iter().copied(), &extra));
    let mut short = [Path::new("a")].into_iter();
    println!("{:?}", batch(&mut short, &extra));

    let flags = [OsStr::new("-O2"), OsStr::new("-g"), OsStr::new("-Wall")];
    println!("{:?}", kept(&mut flags.iter().copied(), &[PathBuf::from("-g")]));

    let mut r = 0..6u32;
    let d: &mut dyn Iterator<Item = u32> = &mut r;
    let first: u32 = d.take(2).sum();
    let rest: Vec<u32> = d.map(|x| x.pow(2)).collect();
    println!("{first} {rest:?} {:?}", r.next());

    let parsed: Vec<Result<u32, _>> = ["7", "x"].iter().copied().map(str::parse::<u32>).collect();
    println!("{:?}", parsed.iter().map(|p| p.is_ok()).collect::<Vec<_>>());
    // (the trait's path with white space between its segments)
    println!("{:?}", std::os::unix::ffi::OsStrExt :: as_bytes(OsStr::new("hi")));
}
