// `for` over what a pointer or a reference gives: an Rc / Arc of a Vec, a slice or an array, a map or an Option behind
// `&mut`, the value a map's entry gives; and what the loop's body does with the pointer and with the items.
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, LinkedList, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

struct Names {
    all: Rc<Vec<String>>,
    few: Arc<[String]>,
    two: Rc<[String; 2]>,
}

fn names() -> Names {
    let v = vec!["a".to_string(), "bc".to_string(), "def".to_string()];
    let few: Arc<[String]> = Arc::from(v[1..].to_vec());
    Names { all: Rc::new(v), few, two: Rc::new(["x".to_string(), "yz".to_string()]) }
}

fn of_len(n: &Names, len: usize) -> &String {
    for x in n.all.iter() {
        if x.len() == len {
            return x;
        }
    }
    for x in n.two.iter().rev() {
        if x.len() > 1 {
            return x;
        }
    }
    &n.few[0]
}

fn sum(m: &mut HashMap<u8, u32>) -> u32 {
    let mut all = 0;
    for (k, v) in m.iter_mut() {
        *v += *k as u32;
    }
    for (_, v) in m {
        *v *= 2;
        all += *v;
    }
    all
}

fn add(m: &mut BTreeMap<u8, Vec<u32>>, key: u8) {
    if let Some(xs) = m.get_mut(&key) {
        for x in xs {
            *x += 1;
        }
    }
    for x in m.entry(key).or_default() {
        *x *= 10;
    }
    for x in m.entry(key + 1).or_insert_with(|| vec![1, 2]).iter_mut() {
        *x += 5;
    }
}

fn keys(m: &BTreeMap<u8, Vec<u32>>) -> Vec<(u8, usize)> {
    let mut out = Vec::new();
    for (k, v) in m.into_iter() {
        out.push((*k, v.len()));
    }
    out
}

struct Opt {
    o: Option<Vec<u8>>,
    r: Result<u8, String>,
}

fn options(x: &mut Opt) -> Vec<u8> {
    for v in x.o.iter_mut() {
        v.push(9);
    }
    let r = &mut x.o;
    for v in r.iter_mut() {
        let mut more = Vec::new();
        for b in v.iter() {
            more.push(*b + 1);
        }
        v.extend(more);
    }
    for v in &mut x.r {
        *v += 1;
    }
    let shared: &Opt = x;
    let mut out = Vec::new();
    for v in &shared.o {
        out.extend(v);
    }
    let o = &shared.o;
    for v in o.iter() {
        out.push(v.len() as u8);
    }
    for v in o {
        out.push(v[0]);
    }
    for v in shared.r.iter() {
        out.push(*v);
    }
    out
}

fn main() {
    let n = names();
    println!("{} {} {}", of_len(&n, 2), of_len(&n, 3), of_len(&n, 9));

    // the pointer itself used, cloned and given another value in the loop
    let mut p = n.all.clone();
    let mut keep: Vec<Rc<Vec<String>>> = vec![];
    for (i, x) in n.all.iter().enumerate() {
        keep.push(p.clone());
        p = Rc::new(vec![x.clone(); i]);
    }
    println!("{} {:?} {}", keep.len(), p, Rc::strong_count(&n.all));
    for (x, i) in n.few.iter().zip(1..) {
        println!("{x} {i} {}", n.few.len());
    }
    for (i, x) in n.two.iter().enumerate().rev() {
        println!("{i} {x} {:?} {}", n.two.first(), n.two.len());
    }
    let nested: Rc<Rc<Vec<u8>>> = Rc::new(Rc::new(vec![1, 2, 3]));
    let mut total = 0;
    for x in nested.iter().copied() {
        total += x;
    }
    println!("{total}");

    let mut m: HashMap<u8, u32> = HashMap::from([(1, 10), (2, 20)]);
    println!("{} {}", sum(&mut m), m[&1] + m[&2]);
    let mut b = BTreeMap::new();
    b.insert(3u8, vec![1u32, 2]);
    add(&mut b, 3);
    add(&mut b, 4);
    println!("{b:?} {:?}", keys(&b));

    let mut q: VecDeque<u8> = (1..4).collect();
    let r = &mut q;
    for x in r.iter_mut() {
        *x *= 2;
    }
    for x in r {
        *x += 1;
    }
    let mut l: LinkedList<u8> = q.iter().copied().collect();
    let r = &mut l;
    for x in r {
        *x += 1;
    }
    println!("{q:?} {l:?}");

    let mut x = Opt { o: Some(vec![1]), r: Ok(4) };
    println!("{:?}", options(&mut x));
    println!("{:?}", options(&mut Opt { o: None, r: Err("e".to_string()) }));

    let c = Rc::new(RefCell::new(vec![1u8, 2]));
    for x in c.borrow_mut().iter_mut() {
        *x += 1;
    }
    let more = c.borrow().clone();
    for x in more.iter() {
        c.borrow_mut().push(*x);
    }
    let g = Arc::new(Mutex::new(HashMap::from([(1u8, 'a')])));
    for (_, v) in g.lock().unwrap().iter_mut() {
        *v = 'b';
    }
    println!("{:?} {:?}", c.borrow(), g.lock().unwrap());
}
