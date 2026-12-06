// `&mut x` passed for a type parameter D by value, where the result names a lifetime D outlives: the borrow lives in the result (the case that
// does not is tests/acg/serde_shapes.rs)
use std::marker::PhantomData;
struct De { n: u32 }
impl De { fn end(&mut self) -> u32 { self.n } }
struct Guard<'a>(PhantomData<&'a ()>);
impl Drop for Guard<'_> { fn drop(&mut self) {} }
fn scoped<'a, D: 'a>(_d: D) -> Guard<'a> { Guard(PhantomData) }
fn main() {
    let mut de = De { n: 1 };
    let g = scoped(&mut de);
    de.end();
    drop(g);
}
