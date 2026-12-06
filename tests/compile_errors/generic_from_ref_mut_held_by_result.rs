// `&mut x` passed for a type parameter D by value, where T::from(d) keeps D: the borrow lives in the result (the case that
// does not is tests/acg/serde_shapes.rs)
struct De { n: u32 }
impl De { fn end(&mut self) -> u32 { self.n } }
struct Wrap<'b>(&'b mut De);
impl<'b> From<&'b mut De> for Wrap<'b> { fn from(d: &'b mut De) -> Self { Wrap(d) } }
fn conv<T: From<D>, D>(d: D) -> T { T::from(d) }
fn main() {
    let mut de = De { n: 1 };
    let w: Wrap = conv(&mut de);
    de.end();
    w.0.n += 1;
}
