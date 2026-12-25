// Objects of std's AsRef (ar_archive_writer's `buf: Box<dyn AsRef<[u8]> + 'a>`): of std's types and the program's own.
use std::borrow::Cow;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

struct Member<'a> {
    buf: Box<dyn AsRef<[u8]> + 'a>,
    id: u8,
}

impl<'a> Member<'a> {
    fn new<T: AsRef<[u8]> + 'a>(buf: T, id: u8) -> Self {
        Self { buf: Box::new(buf), id }
    }
}

struct Own(Vec<u8>);

impl AsRef<[u8]> for Own {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl AsRef<str> for Own {
    fn as_ref(&self) -> &str {
        "own"
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        println!("drop {:?}", self.0);
    }
}

fn sum(data: &[u8]) -> u32 {
    data.iter().map(|&b| b as u32).sum()
}

fn text(x: &dyn AsRef<str>) -> &str {
    x.as_ref()
}

fn generic<T: AsRef<[u8]> + ?Sized>(t: &T) -> usize {
    t.as_ref().len()
}

fn main() {
    let v = [1u8, 2, 3];
    let members = [
        Member::new(&v[..], 1),
        Member::new(vec![4u8], 2),
        Member::new("ab", 3),
        Member::new(String::from("x"), 4),
        Member::new([7u8; 2], 5),
        Member::new(Own(vec![8, 9]), 6),
    ];
    for m in &members {
        // (the Box's as_ref, then the object's)
        let buf = m.buf.as_ref().as_ref();
        println!("{} {buf:?} {} {}", m.id, sum(m.buf.as_ref().as_ref()), generic(&*m.buf));
    }
    let object = members[1].buf.as_ref();
    println!("{:?} {}", object.as_ref(), (*members[2].buf).as_ref().starts_with(b"a"));

    let (rc, cow, boxed): (Rc<str>, Cow<str>, Box<str>) = ("rc".into(), "cow".into(), "boxed".into());
    println!("{} {} {} {} {}", text(&rc), text(&cow), text(&boxed), text(&&"refs"), text(&Own(vec![])));

    let names: [&dyn AsRef<OsStr>; 3] = [&"a", &String::from("b"), &PathBuf::from("c")];
    for n in names {
        print!("{:?} ", n.as_ref());
    }
    let paths: Vec<Box<dyn AsRef<Path>>> = vec![Box::new(PathBuf::from("a/b")), Box::new("c/d")];
    println!("{:?}", paths.iter().map(|p| (**p).as_ref().file_name().unwrap()).collect::<Vec<_>>());

    let shared: Arc<dyn AsRef<[u32]> + Send + Sync> = Arc::new(vec![1u32, 2]);
    println!("{:?}", (*shared).as_ref());
}
