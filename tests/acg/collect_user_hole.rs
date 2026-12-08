// `collect::<FlatSet<_>>()` into a type of the program's with a FromIterator impl: the hole is the iterator's Item (clap_builder)
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FlatSet<T> { inner: Vec<T> }
impl<T: PartialEq + Eq> FlatSet<T> {
    pub(crate) fn new() -> Self { FlatSet { inner: Vec::new() } }
    pub(crate) fn insert(&mut self, value: T) -> bool { for e in &self.inner { if *e == value { return false; } } self.inner.push(value); true }
    pub(crate) fn into_vec(self) -> Vec<T> { self.inner }
}
impl<T: PartialEq + Eq> FromIterator<T> for FlatSet<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self { let mut set = Self::new(); for value in iter { set.insert(value); } set }
}
struct Arg { h: Option<&'static str> }
impl Arg { fn get_help_heading(&self) -> Option<&str> { self.h } }
fn main() {
    let ids = vec![1u32, 2, 1, 3];
    let s = ids.iter().flat_map(|c| if *c == 2 { vec![*c, 4] } else { vec![*c] }).collect::<FlatSet<_>>().into_vec();
    let args = vec![Arg { h: Some("a") }, Arg { h: None }, Arg { h: Some("a") }];
    let hs = args.iter().filter_map(|a| a.get_help_heading()).collect::<FlatSet<_>>();
    println!("{:?} {:?}", s, hs);
}
