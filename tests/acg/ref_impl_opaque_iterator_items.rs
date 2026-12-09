// A binding of an opaque iterator's items, `&P`, whose method the impl for references also has: the opaque type
// stands for the iterator, not for its items, whatever its closure's parameters are (darling's
// `for path in fwd.intersection(..) { path.to_token_stream() }`)
trait Name {
    fn name(&self) -> String;
}
impl<T: ?Sized + Name> Name for &T {
    fn name(&self) -> String {
        format!("&{}", (**self).name())
    }
}
struct P(u32);
impl Name for P {
    fn name(&self) -> String {
        format!("P{}", self.0)
    }
}
struct L(Vec<P>);
impl L {
    fn common<'a>(&'a self, other: &'a L) -> impl Iterator<Item = &'a P> {
        self.0.iter().filter(move |p| other.0.iter().any(|q| q.0 == p.0))
    }
}
fn main() {
    let a = L(vec![P(1), P(2), P(3)]);
    let b = L(vec![P(3), P(1)]);
    for p in a.common(&b) {
        println!("{} {}", p.name(), (&p).name());
    }
}
