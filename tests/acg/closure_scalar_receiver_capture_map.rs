// A scalar capture used as a method's receiver whose result holds no reference (`offset.into()`) in a closure
// passed to `Result::map`: the result holds nothing of the capture's borrow (object's archive.rs)
struct Sym<'d> { name: &'d [u8], off: u64 }
fn names<'d>(data: &mut &'d [u8]) -> Result<&'d [u8], ()> { let (a, b) = data.split_at(1); *data = b; Ok(a) }
struct It<'d> { offs: std::vec::IntoIter<u32>, names: &'d [u8] }
impl<'d> Iterator for It<'d> {
    type Item = Result<Sym<'d>, ()>;
    fn next(&mut self) -> Option<Self::Item> {
        let offset = self.offs.next()?.to_be();
        Some(names(&mut self.names).map(|name| Sym { name, off: offset.into() }))
    }
}
fn main() {
    let d = [1u8, 2, 3];
    let it = It { offs: vec![1, 2].into_iter(), names: &d };
    for s in it { let s = s.unwrap(); println!("{:?} {}", s.name, s.off); }
}
