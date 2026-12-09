// A `for` loop takes Iterator's `next`, not an inherent `next` of the iterator's type beside it (object's
// `for node in &mut self.node_iter` with `NodeIterator::next(&mut self) -> Result<Option<Option<..>>>`)
type Result<T> = std::result::Result<T, ()>;
pub struct Sym<'data> { s: &'data [u8] }
struct Nodes<'data> { v: &'data [u8], i: usize }
impl<'data> Nodes<'data> {
    fn next(&mut self) -> Result<Option<Option<Sym<'data>>>> {
        let Some(&x) = self.v.get(self.i) else { return Ok(None) };
        self.i += 1;
        Ok(Some(if x % 2 == 0 { Some(Sym { s: &self.v[..1] }) } else { None }))
    }
}
impl<'data> Iterator for Nodes<'data> {
    type Item = Result<Option<Sym<'data>>>;
    fn next(&mut self) -> Option<Self::Item> {
        self.next().transpose()
    }
}
pub struct Exports<'data> { node_iter: Nodes<'data> }
impl<'data> Exports<'data> {
    pub fn next(&mut self) -> Result<Option<Sym<'data>>> {
        for node in &mut self.node_iter {
            if let Some(e) = node? {
                return Ok(Some(e));
            }
        }
        Ok(None)
    }
}
fn main() {
    let d = [1u8, 2, 3, 4];
    let mut e = Exports { node_iter: Nodes { v: &d, i: 0 } };
    println!("{:?} {:?} {:?}", e.next().map(|o| o.map(|s| s.s.len())), e.next().is_ok(), e.next().map(|o| o.is_none()));
}
