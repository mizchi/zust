// BTreeSet's `get` / `take` / `replace`: the set's own element, which is equal to the one asked with but not it
use std::borrow::Borrow;
use std::cmp::Ordering;
use std::collections::BTreeSet;

// (equal by the first field alone)
#[derive(Debug, Clone)]
struct K(u8, u8);
impl PartialEq for K {
    fn eq(&self, o: &K) -> bool {
        self.0 == o.0
    }
}
impl Eq for K {}
impl PartialOrd for K {
    fn partial_cmp(&self, o: &K) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for K {
    fn cmp(&self, o: &K) -> Ordering {
        self.0.cmp(&o.0)
    }
}

// (a set of references looked up by one: `&K: Borrow<K>`)
struct Params<'a> {
    all: BTreeSet<&'a K>,
    used: BTreeSet<&'a K>,
}
impl<'a> Params<'a> {
    fn visit(&mut self, k: &K) {
        if let Some(k) = self.all.get(k) {
            self.used.insert(k);
        }
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Name(String);
impl Borrow<str> for Name {
    fn borrow(&self) -> &str {
        &self.0
    }
}
impl Drop for Name {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn find<T: Ord + Clone>(s: &BTreeSet<T>, k: &T) -> Option<T> {
    s.get(k).cloned()
}

fn main() {
    let mut s: BTreeSet<K> = [K(1, 1), K(2, 2), K(3, 3)].into();
    println!("{:?} {:?}", s.get(&K(2, 9)), s.get(&K(4, 0)));
    println!("{:?} {:?} {:?}", s.replace(K(1, 7)), s.replace(K(5, 5)), s);
    println!("{:?} {:?} {:?}", s.take(&K(2, 0)), s.take(&K(2, 0)), s);

    let v = [K(1, 1), K(2, 2)];
    let mut p = Params { all: v.iter().collect(), used: BTreeSet::new() };
    p.visit(&K(2, 8));
    p.visit(&K(4, 8));
    println!("{:?}", p.used);

    let mut t: BTreeSet<String> = ["a".to_string(), "b".to_string()].into();
    println!("{:?} {:?} {:?}", t.get("a"), t.get(&String::from("b")), t.get("z"));
    println!("{:?} {:?}", t.take("a"), t);
    println!("{:?}", BTreeSet::from(["x", "y"]).get("y"));
    println!("{:?}", find(&[1, 2].into(), &2));

    let mut n: BTreeSet<Name> = ["p", "q"].map(|s| Name(s.into())).into();
    println!("{:?} {:?}", n.get("q"), n.get("r"));
    println!("{:?} {:?}", n.take("p"), n.take("p"));
    println!("{:?}", n.replace(Name("q".into())));
    println!("{}", n.len());
}
