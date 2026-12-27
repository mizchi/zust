// A result naming an argument's type parameter through an associated type that is not `'static` (`type Kept: 'x`) may
// hold the argument's borrow; one bounded by `'static` does not.
trait Keep<'x> {
    type Kept: std::fmt::Debug + 'x;
    type Len: std::fmt::Debug + 'static;
    fn keep(self) -> Self::Kept;
    fn len(self) -> Self::Len;
}
impl<'a> Keep<'a> for &'a String {
    type Kept = &'a str;
    type Len = usize;
    fn keep(self) -> &'a str {
        self
    }
    fn len(self) -> usize {
        String::len(self)
    }
}
fn len<'x, K: Keep<'x>>(k: K) -> Option<K::Len> {
    Some(k.len())
}
fn keep<'x, K: Keep<'x>>(k: K) -> Option<K::Kept> {
    Some(k.keep())
}
fn main() {
    let a = String::from("a");
    let r = &a;
    let n = len(r);
    drop(a);
    let b = String::from("b");
    let r = &b;
    let kept = keep(r);
    drop(b);
    println!("{n:?} {kept:?}");
}
