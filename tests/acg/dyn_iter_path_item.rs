// `&mut dyn Iterator<Item = &Path>`: the Item of `next` and of a by-value adapter (`peekable`, `map`, `chain`)
// typed at the call, so a method chain on it resolves (cc's `objs.next_if(|p| p.as_os_str().len() <= n)`)
use std::path::{Path, PathBuf};

fn batch<'a>(objs: &mut dyn Iterator<Item = &'a Path>, more: &'a [PathBuf]) -> Vec<usize> {
    let mut objs = objs.chain(more.iter().map(core::ops::Deref::deref)).peekable();
    let mut sizes = Vec::new();
    while objs.peek().is_some() {
        let mut remaining = 6usize;
        let mut batch = Vec::new();
        while let Some(path) = objs.next_if(|peek| batch.is_empty() || peek.as_os_str().len() <= remaining) {
            batch.push(path);
            remaining = remaining.saturating_sub(path.as_os_str().len());
        }
        sizes.push(batch.len());
    }
    sizes
}

fn first_len<'a>(objs: &mut dyn Iterator<Item = &'a Path>) -> usize {
    let p = objs.next().unwrap();
    p.as_os_str().len() + p.to_path_buf().as_os_str().len()
}

fn mapped<'a>(objs: &mut dyn Iterator<Item = &'a str>) -> usize {
    let mut m = objs.map(|s| s);
    m.next().map_or(0, |s| s.trim().len())
}

// (`collect` through the reference: the collection's elements are the Item, so `v[0]` is a `&str`)
fn collected(it: &mut dyn Iterator<Item = &str>) -> usize {
    let v: Vec<_> = it.collect();
    v[0].len()
}

fn main() {
    let a = [Path::new("ab"), Path::new("cde"), Path::new("f")];
    let more = vec![PathBuf::from("ghij"), PathBuf::from("k")];
    println!("{:?}", batch(&mut a.iter().copied(), &more));
    println!("{}", first_len(&mut a.iter().copied()));
    println!("{}", mapped(&mut ["xyz", "w"].into_iter()));

    let dst = Path::new("/out/libfoo.a");
    println!("{}", dst.with_file_name(format!("{}.lib", "foo")).display());
    println!("{}", Path::new("dir/").with_file_name("x").display());
    println!("{}", Path::new("/").with_file_name("x").display());
    println!("{}", collected(&mut ["abcd", "e"].into_iter()));
    // (a trailing `.` component is not the name: `a/.` and `a/./` both name `a`)
    for p in ["a/.", "a/./", "b/c/.", ".", "/."] {
        println!("{:?} {}", Path::new(p).file_name(), Path::new(p).with_file_name("x").display());
    }
    let mut b = PathBuf::from("a/b.txt");
    b.set_file_name("c.rs");
    println!("{}", b.display());
}
