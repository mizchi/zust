// A program's own `impl From<X> for Box<dyn Error + ..>` for a type that is not itself an Error (anyhow's `impl
// From<anyhow::Error> for Box<dyn StdError + Send + Sync>`): `x.into()` / `From::from(x)` call that impl
use std::error::Error as StdError;
use std::fmt;
#[derive(Debug)]
struct Inner(u32);
impl fmt::Display for Inner { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, "inner {}", self.0) } }
impl StdError for Inner {}
struct Wrapper { inner: Inner }
impl From<Wrapper> for Box<dyn StdError + Send + Sync + 'static> {
    fn from(w: Wrapper) -> Self { Box::new(w.inner) }
}
impl From<Wrapper> for Box<dyn StdError + 'static> {
    fn from(w: Wrapper) -> Self { Box::new(Inner(w.inner.0 + 100)) }
}
fn main() {
    let a: Box<dyn StdError + Send + Sync> = Wrapper { inner: Inner(1) }.into();
    println!("{} {}", a, a.downcast_ref::<Inner>().map(|i| i.0).unwrap_or(0));
    let b: Box<dyn StdError + Send + Sync + 'static> = From::from(Wrapper { inner: Inner(2) });
    println!("{}", b);
    let c: Box<dyn StdError> = Wrapper { inner: Inner(3) }.into();
    println!("{}", c);
}
