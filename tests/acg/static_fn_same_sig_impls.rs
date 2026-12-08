// `K::js()` with K: A in a generic impl, checked with K = String where String has `js` of two traits with the
// same signature (schemars' `String::json_schema` beside another trait's): either gives the call's types
use std::collections::BTreeSet;
struct S(Vec<String>);
impl S {
    fn items(&self) -> Option<&Vec<String>> { if self.0.is_empty() { None } else { Some(&self.0) } }
}
trait A { fn js() -> S; }
trait B { fn js() -> S; }
impl A for String { fn js() -> S { S(vec!["b".into(), "a".into(), "b".into()]) } }
impl B for String { fn js() -> S { S(vec![]) } }
struct W<K>(K);
impl<K: A> A for W<K> {
    fn js() -> S {
        let k = K::js();
        let Some(items) = k.items() else { return S(vec![]) };
        let mut set = BTreeSet::new();
        for i in items {
            set.insert(i.as_str());
        }
        S(set.into_iter().map(|s| s.to_owned()).collect())
    }
}
fn main() {
    println!("{:?}", <W<String> as A>::js().0);
    println!("{:?}", <String as B>::js().0);
}
