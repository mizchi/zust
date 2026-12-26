// A std Box's, Rc's or Arc's Hash is its target's: of a tuple, an Option or a derived struct too, in a derived Hash
// of a field of one (ureq's `#[derive(Hash)] struct ClientCert(Arc<(Vec<Certificate>, PrivateKey)>)`)
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Hash, PartialEq, Eq, Debug)]
struct Point {
    x: i32,
    y: i32,
}

#[derive(Hash)]
struct Cert(Arc<(Vec<u8>, String)>);

#[derive(Hash)]
struct Holder {
    pair: Rc<(u8, u16)>,
    opt: Arc<Option<u8>>,
    point: Box<Point>,
    shared: Arc<Point>,
    boxed: Box<(char, bool)>,
}

fn digest<T: Hash>(t: &T) -> u64 {
    let mut s = DefaultHasher::new();
    t.hash(&mut s);
    s.finish()
}

fn main() {
    let a = Arc::new((1u8, 2u16));
    let mut s = DefaultHasher::new();
    a.hash(&mut s);
    let direct = digest(&(1u8, 2u16));
    println!("{}", s.finish() == direct);

    let r = Rc::new(Some(7u8));
    let mut s = DefaultHasher::new();
    r.hash(&mut s);
    println!("{}", s.finish() == digest(&Some(7u8)));

    let p = Arc::new(Point { x: 3, y: 4 });
    let mut s = DefaultHasher::new();
    (&p).hash(&mut s);
    println!("{}", s.finish() == digest(&Point { x: 3, y: 4 }));

    let b = Box::new((1u8, 2u16));
    let mut s = DefaultHasher::new();
    b.hash(&mut s);
    println!("{}", s.finish() == direct);

    let c = Cert(Arc::new((vec![1, 2, 3], "key".to_string())));
    println!("{}", digest(&c) == digest(&(vec![1u8, 2, 3], "key".to_string())));

    let h = Holder {
        pair: Rc::new((5, 6)),
        opt: Arc::new(None),
        point: Box::new(Point { x: 1, y: 2 }),
        shared: Arc::new(Point { x: 8, y: 9 }),
        boxed: Box::new(('z', true)),
    };
    let mut s = DefaultHasher::new();
    (5u8, 6u16).hash(&mut s);
    None::<u8>.hash(&mut s);
    Point { x: 1, y: 2 }.hash(&mut s);
    Point { x: 8, y: 9 }.hash(&mut s);
    ('z', true).hash(&mut s);
    println!("{}", digest(&h) == s.finish());

    let n = Arc::new(41i32);
    let t = Rc::new(String::from("x"));
    let v = Rc::new(vec![1u8, 2]);
    println!("{} {} {}", digest(&n) == digest(&41i32), digest(&t) == digest(&"x".to_string()), digest(&v) == digest(&vec![1u8, 2]));
    let mut s = DefaultHasher::new();
    Hash::hash(&a, &mut s);
    println!("{}", s.finish() == direct);
    let nested = Arc::new(Box::new((1u8, 2u16)));
    println!("{}", digest(&nested) == direct);
}
