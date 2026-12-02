// A struct with no lifetime parameters holding a trait object (`Arc<dyn PrefilterI>`, `Box<dyn Tr>`) holds no reference:
// its objects are `'static`, so one made from a borrow of a local is returned (regex-automata's
// `ReverseSuffix::new`, its Prefilter built from `&[lcs]` of a local Seq)
use std::sync::Arc;
trait PrefilterI: Send + Sync {
    fn len(&self) -> usize;
}
struct M(Vec<u8>);
impl PrefilterI for M {
    fn len(&self) -> usize {
        self.0.len()
    }
}
#[derive(Clone)]
struct Prefilter {
    pre: Arc<dyn PrefilterI>,
}
impl Prefilter {
    fn new<B: AsRef<[u8]>>(needles: &[B]) -> Option<Prefilter> {
        let n = needles.first()?.as_ref().to_vec();
        Some(Prefilter { pre: Arc::new(M(n)) })
    }
}
struct Seq(Vec<Vec<u8>>);
impl Seq {
    fn lcs(&self) -> Option<&[u8]> {
        self.0.first().map(|v| v.as_slice())
    }
}
fn build(core: u32) -> Result<(u32, Prefilter), u32> {
    let suffixes = Seq(vec![vec![1, 2, 3]]);
    let lcs = match suffixes.lcs() {
        None => return Err(core),
        Some(l) => l,
    };
    let pre = match Prefilter::new(&[lcs]) {
        Some(p) => p,
        None => return Err(core),
    };
    Ok((core, pre))
}
fn main() {
    println!("{:?}", build(4).map(|(c, p)| (c, p.pre.len())).ok());
}
