// A `&mut self` method whose result names only the lifetime of what self points to (`fn next(&mut self) ->
// Result<Option<(u8, Op<'data>)>, ()>`): the result holds none of the receiver's loan (object's macho/import.rs)
#[derive(Clone, Copy, Debug)]
enum Op<'data> { Sym(&'data [u8]), Done }
struct OpIter<'data> { data: &'data [u8] }
impl<'data> OpIter<'data> {
    fn next(&mut self) -> Result<Option<(u8, Op<'data>)>, ()> {
        if self.data.is_empty() { return Ok(None); }
        let (a, b) = self.data.split_at(1);
        self.data = b;
        Ok(Some((a[0], if a[0] == 0 { Op::Done } else { Op::Sym(a) })))
    }
}
struct Imp<'data> { binds: [OpIter<'data>; 2], index: usize, symbol: Option<&'data [u8]> }
impl<'data> Imp<'data> {
    fn next(&mut self) -> Result<Option<&'data [u8]>, ()> {
        loop {
            let Some(iter) = self.binds.get_mut(self.index) else { return Ok(None); };
            let Some((_op, operation)) = iter.next()? else { self.index += 1; continue; };
            match operation {
                Op::Sym(name) => { self.symbol = Some(name); }
                Op::Done => { if let Some(s) = self.symbol { return Ok(Some(s)); } }
            }
        }
    }
}
fn main() {
    let d = [1u8, 0, 2, 0];
    let mut i = Imp { binds: [OpIter { data: &d[..2] }, OpIter { data: &d[2..] }], index: 0, symbol: None };
    while let Ok(Some(s)) = i.next() { println!("{:?}", s); }
}
