use std::borrow::Borrow;
use std::ops::Deref;
#[derive(Eq)]
struct Name(String);
impl Deref for Name {
    type Target = str;
    fn deref(&self) -> &str {
        self.0.as_str()
    }
}
impl PartialEq for Name {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
trait Equivalent<K: ?Sized> {
    fn equivalent(&self, key: &K) -> bool;
}
impl<Q: Eq + ?Sized, K: Borrow<Q> + ?Sized> Equivalent<K> for Q {
    fn equivalent(&self, key: &K) -> bool {
        PartialEq::eq(self, key.borrow())
    }
}
fn contains<Q: Equivalent<Name> + ?Sized>(key: &Q, value: &Name) -> bool {
    key.equivalent(value)
}
fn main() {
    let name = Name(String::from("abc"));
    println!("{}", contains(&name, &name));
}
