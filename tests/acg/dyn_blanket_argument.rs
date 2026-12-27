use std::borrow::Borrow;
trait Key {
    fn name(&self) -> &str;
}
impl Key for String {
    fn name(&self) -> &str {
        self.as_str()
    }
}
impl<'a> Borrow<dyn Key + 'a> for String {
    fn borrow(&self) -> &(dyn Key + 'a) {
        self
    }
}
impl PartialEq for dyn Key + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.name() == other.name()
    }
}
impl Eq for dyn Key + '_ {}
trait Equivalent<K: ?Sized> {
    fn equivalent(&self, key: &K) -> bool;
}
impl<Q: Eq + ?Sized, K: Borrow<Q> + ?Sized> Equivalent<K> for Q {
    fn equivalent(&self, key: &K) -> bool {
        PartialEq::eq(self, key.borrow())
    }
}
fn contains<Q: Equivalent<String> + ?Sized>(key: &Q, value: &String) -> bool {
    key.equivalent(value)
}
fn compare<'a, Q: Equivalent<String> + ?Sized>(
    key: &'a Q,
    values: &'a [String],
) -> impl Fn(usize) -> bool + 'a {
    move |index| Q::equivalent(key, &values[index])
}
fn main() {
    let name = String::from("abc");
    let key: &dyn Key = &name;
    println!("{}", contains(key, &name));
    let items = [String::from("other"), name.clone()];
    let matches = compare(key, &items);
    println!("{} {}", matches(0), matches(1));
}
