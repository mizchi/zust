// Rc / Arc compare, order and hash by their values, as std's (`Rc::new(5) == Rc::new(5)`), whatever the value
// (`Arc<str>`, `Rc<[u8]>`), so they key maps and sets; a map keyed by `Arc<str>` is looked up with a `&str`
// (std's `Arc<T>: Borrow<T>`, regex-automata's `name_to_index.get(name)`)
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
// (a type recursive through an Rc: its comparison and hash are not expanded in place forever)
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Foo {
    Base(usize),
    Next(Rc<Foo>),
}
fn main() {
    let x = Foo::Next(Rc::new(Foo::Next(Rc::new(Foo::Base(4)))));
    let y = Foo::Next(Rc::new(Foo::Next(Rc::new(Foo::Base(5)))));
    let mut fs = HashSet::new();
    fs.insert(Rc::new(x));
    println!("{} {} {}", fs.contains(&Rc::new(Foo::Next(Rc::new(Foo::Next(Rc::new(Foo::Base(4))))))), fs.iter().next().map(|f| **f < y).unwrap(), fs.contains(&Rc::new(y)));
    println!("{} {}", Rc::new(5u8) == Rc::new(5u8), Arc::new(String::from("a")) == Arc::new(String::from("b")));
    let a: Rc<str> = Rc::from("x");
    let b: Rc<str> = Rc::from("y");
    println!("{} {} {}", a == b, a < b, Rc::new(3) < Rc::new(4));
    let mut m: HashMap<Arc<str>, usize> = HashMap::new();
    m.insert(Arc::from("a"), 1);
    m.insert(Arc::from("bc"), 2);
    let k: Arc<str> = Arc::from("bc");
    let name: &str = "a";
    println!("{:?} {:?} {:?} {}", m.get(&k), m.get(name), m.get("zz"), m.contains_key("bc"));
    let mut s: HashSet<Rc<u32>> = HashSet::new();
    s.insert(Rc::new(4));
    println!("{} {}", s.contains(&Rc::new(4)), s.contains(&Rc::new(5)));
    let mut v: HashMap<Arc<[u8]>, char> = HashMap::new();
    v.insert(Arc::from(vec![1u8, 2]), 'x');
    println!("{:?} {:?}", v.get(&Arc::from(vec![1u8, 2])), v.get(&[1u8, 2][..]));
    let t: BTreeSet<Rc<str>> = ["b", "a", "c"].iter().map(|x| Rc::from(*x)).collect();
    println!("{:?}", t);
}
