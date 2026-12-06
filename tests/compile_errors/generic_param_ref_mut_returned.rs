// `&mut x` passed for a type parameter D by value, where the result is D itself: the borrow lives in the result (the case that
// does not is tests/acg/serde_shapes.rs)
struct De { n: u32 }
impl De { fn end(&mut self) -> u32 { self.n } }
fn keep<D>(d: D) -> D { d }
fn main() {
    let mut de = De { n: 1 };
    let v = keep(&mut de);
    de.end();
    v.n += 1;
}
