use std::path::{Path, PathBuf};
#[derive(Debug)]
enum E {
    Folder(PathBuf),
}
fn f(path: &Path) -> E {
    E::Folder(path.into())
}
fn g(path: &Path) -> PathBuf {
    path.into()
}
fn h(s: &str) -> String {
    s.into()
}
fn main() {
    println!("{:?} {:?} {}", f(Path::new("/a")), g(Path::new("/b")), h("c"));
}
pub struct IntoP<F, O1, O2> {
    f: F,
    p: std::marker::PhantomData<(O1, O2)>,
}
pub trait Parser<I, O, E> {
    fn parse(&mut self, input: I) -> Result<(I, O), E>;
    fn into<O2: From<O>>(self) -> IntoP<Self, O, O2>
    where
        Self: Sized,
    {
        IntoP { f: self, p: std::marker::PhantomData }
    }
}
impl<'a, I, O, E, F> Parser<I, O, E> for F
where
    F: FnMut(I) -> Result<(I, O), E> + 'a,
{
    fn parse(&mut self, i: I) -> Result<(I, O), E> {
        self(i)
    }
}
