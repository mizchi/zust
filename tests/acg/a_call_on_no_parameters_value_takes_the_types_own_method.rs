//! A method call on a value that is no type parameter's, of the type that the parameter has in the instance, is the
//! type's own: `y.len() + 1` of a `for y in &names`, beside a `T: Len` at String
use std::collections::BTreeMap;
trait Len {
    fn len(&self) -> String;
}
impl Len for String {
    fn len(&self) -> String {
        "bound".into()
    }
}
impl Len for Vec<u8> {
    fn len(&self) -> String {
        "bytes".into()
    }
}
struct Holder {
    names: Vec<String>,
    by: BTreeMap<u8, String>,
}
impl Holder {
    fn first(&self) -> &String {
        &self.names[0]
    }
    fn all(&self) -> impl Iterator<Item = &String> {
        self.names.iter()
    }
}
fn f<T: Len>(xs: &[T], h: &Holder) {
    for x in xs {
        print!("{}{} ", x.len(), h.first().len() + 1);
    }
    for y in &h.names {
        print!("{} ", y.len() + 1);
    }
    for (k, y) in &h.by {
        print!("{} ", y.len() + *k as usize);
    }
    let total: usize = h.all().map(|y| y.len()).sum();
    let longest = h.names.iter().max_by_key(|y| y.len()).map(|y| y.len() * 2);
    let mixed: Vec<(String, usize)> = xs.iter().zip(&h.names).map(|(x, y)| (x.len(), y.len() - 1)).collect();
    if let Some(y) = h.names.last() {
        print!("{} ", 10 - y.len());
    }
    println!("{total} {longest:?} {mixed:?}");
}
fn main() {
    let h = Holder {
        names: vec!["ab".into(), "cde".into()],
        by: BTreeMap::from([(1, "x".to_string()), (2, "yz".to_string())]),
    };
    f(&["q".to_string(), "r".to_string()], &h);
    f(&[vec![1u8]], &h);
}
