// The slice or the str of a Vec or a String with no allocation is `Some` in an Option, whatever it is taken by: a
// coercion, a deref, a range or a method (their data pointer is null, which `Option<&[T]>` has for its None)
#![allow(unused)]
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::convert::TryFrom;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::sync::Arc;

fn id<T>(t: T) -> Option<T> {
    Some(t)
}
struct Own(String);
impl Deref for Own {
    type Target = String;
    fn deref(&self) -> &String {
        &self.0
    }
}
struct Both {
    s: String,
    v: Vec<u64>,
}
impl Both {
    fn text(&self) -> Option<&str> {
        Some(&self.s)
    }
    fn slice(&self) -> Option<&[u64]> {
        Some(&self.v)
    }
    fn slice_mut(&mut self) -> Option<&mut [u64]> {
        Some(&mut self.v)
    }
}
struct Held<'a> {
    n: Option<&'a str>,
    v: Option<&'a [u64]>,
}

fn coerced() {
    let (s, mut v) = (String::new(), Vec::<u64>::new());
    println!("{:?} {:?}", id::<&str>(&s), id::<&[u64]>(&v));
    let (text, slice): (&str, &[u64]) = (&s, &v);
    println!("{:?} {:?} {:?} {:?}", Some(text), Some(slice), Some(&s as &str), Some(&v as &[u64]));
    let held = Held { n: Some(&s), v: Some(&v) };
    println!("{} {}", held.n.is_some(), held.v.is_some());
    let mut both = Both { s: String::new(), v: vec![] };
    println!("{:?} {:?}", both.text(), both.slice());
    println!("{:?}", both.slice_mut());
    let (r, b, own) = (Rc::new(String::new()), Box::new(String::new()), Own(String::new()));
    let all: [Option<&str>; 3] = [Some(&r), Some(&b), Some(&own)];
    println!("{all:?}");
    let map: HashMap<i32, String> = [(1, String::new())].into();
    let found: Option<&str> = Some(&map[&1]);
    println!("{found:?}");
    println!("{:?} {:?}", Some(Cow::Borrowed(&*s)), Some::<Cow<[u64]>>(Cow::Borrowed(&v)));
    println!("{:?} {:?}", Some(String::new().leak()), Some(Vec::<u64>::new().leak()));
    let mut o: Option<&str> = Some("k");
    o.replace(&s);
    println!("{o:?}");
}

fn derefs() {
    let mut v: Vec<u64> = Vec::new();
    println!("{:?}", Some(&*v));
    println!("{:?}", Some(&mut *v));
    println!("{:?}", Some(v.deref()));
    println!("{:?}", Some(v.deref_mut()));
    println!("{:?}", Some(v.as_slice()));
    println!("{:?}", Some(v.as_mut_slice()));
}

fn ranges() {
    let mut v: Vec<u64> = Vec::new();
    println!("{:?}", Some(&v[..]));
    println!("{:?}", Some(&mut v[..]));
    println!("{:?}", Some(&v[0..0]));
    println!("{:?}", Some(&(*v)[..]));
    println!("{:?}", v.get(..));
    println!("{:?}", v.get(0..0));
    println!("{:?}", v.get(..0));
    println!("{:?}", v.get_mut(..));
    println!("{:?}", unsafe { Some(v.get_unchecked(..)) });
}

fn methods() {
    let mut v: Vec<u64> = Vec::new();
    println!("{:?}", Some(v.split_at(0)));
    println!("{:?}", v.split_at(0).1.get(..));
    println!("{:?}", { let (a, b) = v.split_at_mut(0); (Some(a), Some(b)) });
    println!("{:?}", v.split_at_checked(0));
    println!("{:?}", Some(v.chunks_exact(2).remainder()));
    println!("{:?}", v.first_chunk::<0>());
    println!("{:?}", v.split(|_| true).next());
    println!("{:?}", v.strip_prefix(&[]));
    println!("{:?}", Some(v.iter().as_slice()));
    println!("{:?}", Some(v.iter_mut().into_slice()));
    println!("{:?}", <&[u64; 0]>::try_from(&v[..]).ok());
}

fn patterns() {
    let mut v: Vec<u64> = Vec::new();
    println!("{:?}", match &v[..] { [a @ ..] => Some(a) });
    println!("{:?}", match v.as_mut_slice() { [r @ ..] => Some(r) });
    println!("{:?}", if let [r @ ..] = &*v { Some(r) } else { None });
}

fn inside() {
    let w: Vec<Vec<u16>> = vec![vec![]];
    println!("{:?} {:?} {:?}", Some(&*w[0]), Some(&w[0][..]), w[0].get(..));
    println!("{:?} {:?}", w.first().map(|x| &x[..]), w.iter().map(|x| Some(&**x)).next());
    println!("{:?} {:?}", w.first().and_then(|x| x.get(..)), w.first().map(Vec::as_slice));
    let c = RefCell::new(Vec::<i8>::new());
    println!("{:?} {:?}", Some(&**c.borrow()), Some(&c.borrow()[..]));
    println!("{:?}", c.borrow_mut().get_mut(..));
    let (r, a) = (Rc::new(Vec::<u8>::new()), Arc::new(Vec::<u8>::new()));
    println!("{:?} {:?} {:?} {:?}", Some(&**r), Some(&r[..]), r.get(..), a.get(0..));
}

fn main() {
    coerced();
    derefs();
    ranges();
    methods();
    patterns();
    inside();
}
