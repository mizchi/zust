// Indexing through an Rc, an Arc or a Box, and through references to one, as rustc's autoderef does (#2314): an
// element and a range of the Vec / slice it points to (`tokens[i..]` of a `&mut Arc<Vec<T>>`, zust's lexer), a
// method on such a range, a String's range, a HashMap's / BTreeMap's key and a VecDeque's index
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

fn first_from(tokens: &mut Arc<Vec<(u8, usize, usize)>>, at: impl Fn(&[(u8, usize, usize)]) -> bool) -> Option<usize> {
    (0..tokens.len()).find(|&i| at(&tokens[i..]))
}

fn elems(t: &Arc<Vec<u8>>, r: &mut Rc<Vec<u8>>) -> (u8, usize, usize, u8) {
    let s = &t[..];
    let rr = &t;
    (t[1] + s[0] + rr[2], t[1..].len(), r[1..].iter().count(), r[0])
}

fn tail(t: &Arc<String>) -> &str {
    &t[1..]
}

fn boxed_tail(t: &Box<String>) -> &str {
    &t[2..]
}

fn upper(t: &mut Box<String>) {
    t[1..].make_ascii_uppercase();
    let s = &mut t[..1];
    s.make_ascii_lowercase();
}

fn reversed(t: &mut Box<Vec<u8>>) {
    t[1..].reverse();
}

fn get(m: &Arc<HashMap<u8, u8>>, d: &Rc<VecDeque<u8>>) -> (u8, u8) {
    (m[&1], d[1])
}

struct Lexer {
    toks: Arc<Vec<u8>>,
    name: Arc<String>,
}

impl Lexer {
    fn rest(&self, i: usize) -> usize {
        self.toks[i..].iter().count() + self.name[i..].len()
    }
}

fn main() {
    let mut tokens = Arc::new(vec![(1u8, 0usize, 1usize), (2, 1, 2), (3, 2, 4)]);
    println!("{:?}", first_from(&mut tokens, |t| t[0].0 == 2 && t.len() == 2));
    println!("{:?}", first_from(&mut tokens, |t| t.is_empty()));

    let mut r = Rc::new(vec![9u8, 8, 7, 6]);
    println!("{:?}", elems(&Arc::new(vec![1, 2, 3]), &mut r));

    let owned = Arc::new(vec![5u8, 6, 7]);
    println!("{} {:?} {}", owned[1..].len(), owned[1..].to_vec(), owned[..2].iter().sum::<u8>());
    let sl: Arc<[u8]> = Arc::from(vec![1u8, 2, 3]);
    let boxed = Box::new(vec![4u8, 5]);
    println!("{} {:?}", sl[1..].len(), boxed[1..].first());

    let s = Arc::new(String::from("héllo"));
    let rs = Rc::new(String::from("abc"));
    println!("{} {} {} {}", tail(&s), &s[3..], rs[1..].len(), rs[..1].to_string());

    let mut b = Box::new(String::from("Abcd"));
    upper(&mut b);
    println!("{} {}", b, boxed_tail(&b));
    let mut bv = Box::new(vec![1u8, 2, 3]);
    reversed(&mut bv);
    println!("{bv:?}");

    let mut m = HashMap::new();
    m.insert(1u8, 7u8);
    let d: VecDeque<u8> = [4u8, 5, 6].into_iter().collect();
    println!("{:?}", get(&Arc::new(m.clone()), &Rc::new(d)));
    let bm = Box::new(m);
    let mut t = BTreeMap::new();
    t.insert("k", 3i32);
    let rt = Rc::new(t);
    println!("{} {}", bm[&1], rt[&"k"]);

    let lx = Lexer { toks: Arc::new(vec![1, 2, 3]), name: Arc::new("lexer".into()) };
    println!("{}", lx.rest(1));
}
