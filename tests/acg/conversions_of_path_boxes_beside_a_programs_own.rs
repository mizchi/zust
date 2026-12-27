// std's conversions of `Path` / `PathBuf` into `Box` / `Rc` / `Arc`, beside a program's `From<&U> for Box<Path>` and
// `From<&U> for Arc<U>` (camino's), and a trait implemented for `Box<Path>`.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

#[repr(transparent)]
struct UPath(Path);
struct UBuf(PathBuf);
impl UPath {
    fn new(p: &str) -> &UPath {
        unsafe { &*(Path::new(p) as *const Path as *const UPath) }
    }
}
impl AsRef<Path> for UPath {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}
impl From<&'_ UPath> for Arc<UPath> {
    fn from(path: &UPath) -> Arc<UPath> {
        let arc: Arc<Path> = Arc::from(AsRef::<Path>::as_ref(path));
        unsafe { Arc::from_raw(Arc::into_raw(arc) as *const UPath) }
    }
}
impl From<&'_ UPath> for Box<Path> {
    fn from(path: &UPath) -> Box<Path> {
        AsRef::<Path>::as_ref(path).into()
    }
}
impl From<&'_ UPath> for Rc<Path> {
    fn from(path: &UPath) -> Rc<Path> {
        AsRef::<Path>::as_ref(path).into()
    }
}
impl From<UBuf> for Arc<UPath> {
    fn from(path: UBuf) -> Arc<UPath> {
        let arc: Arc<Path> = Arc::from(path.0);
        unsafe { Arc::from_raw(Arc::into_raw(arc) as *const UPath) }
    }
}
impl From<UBuf> for Rc<Path> {
    fn from(path: UBuf) -> Rc<Path> {
        path.0.into()
    }
}

trait Len {
    fn len_of(&self) -> usize;
    fn more(&self) -> usize {
        self.len_of() + 1
    }
}
impl Len for Box<Path> {
    fn len_of(&self) -> usize {
        self.as_os_str().len()
    }
}
fn len<T: Len>(t: &T) -> usize {
    t.len_of() * 10 + t.more()
}

fn main() {
    let p = UPath::new("a/b.txt");
    let a: Arc<UPath> = Arc::from(p);
    let b: Box<Path> = p.into();
    let c: Box<Path> = Box::from(p);
    let d: Box<Path> = <Box<Path> as From<&UPath>>::from(p);
    let e: Rc<Path> = Rc::from(p);
    println!(
        "{} {} {:?} {} {}",
        a.0.display(),
        b.display(),
        c,
        d.display(),
        e.display()
    );
    let f: Arc<UPath> = UBuf(PathBuf::from("x/y")).into();
    let g: Rc<Path> = UBuf(PathBuf::from("x/z")).into();
    println!("{} {}", f.0.display(), g.display());
    let own = PathBuf::from("q/r");
    let h: Arc<Path> = Arc::from(own.clone());
    let i: Rc<Path> = own.clone().into();
    let j: Box<Path> = own.into_boxed_path();
    println!("{} {} {}", h.display(), i.display(), j.display());
    println!("{} {} {} {}", len(&j), j.len_of(), j.more(), Len::len_of(&b));
}
