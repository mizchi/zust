// `&mut x` passed for a type parameter D by value, where the result holds D: the borrow lives in the result (the case that
// does not is tests/acg/serde_shapes.rs)
struct De { n: u32 }
impl De { fn end(&mut self) -> u32 { self.n } }
fn wrap<D>(d: D) -> Option<D> { Some(d) }
fn main() {
    let mut de = De { n: 1 };
    let v = wrap(&mut de);
    de.end();
    if let Some(r) = v { r.n += 1; }
}
