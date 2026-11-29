// Box<str> (#315): built from a &str or a String, its str methods through the deref, back into a String, cloned
// (also as a derived field), compared, and Box<[T]> fields cloned alike
use std::fmt;

#[derive(Clone)]
struct Ident {
    sym: Box<str>,
    raw: bool,
}

impl Ident {
    fn new(s: &str) -> Ident {
        Ident { sym: Box::from(s), raw: false }
    }
    fn is(&self, other: &str) -> bool {
        if other.starts_with("r#") { *self.sym == other[2..] } else { *self.sym == *other }
    }
}

impl PartialEq for Ident {
    fn eq(&self, other: &Ident) -> bool {
        self.sym == other.sym && self.raw == other.raw
    }
}

impl fmt::Display for Ident {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.sym)
    }
}

#[derive(Clone, Debug)]
struct W {
    xs: Box<[String]>,
    ys: Box<[u16]>,
    s: Box<str>,
}

// (an element with a clone of its own and nothing to drop: its clone is called, not its bytes copied)
#[derive(Debug)]
struct E(u32);

impl Clone for E {
    fn clone(&self) -> E {
        E(self.0 + 1)
    }
}

// (and zero-sized elements: no bytes to copy)
#[derive(Clone, Debug)]
struct V {
    es: Box<[E]>,
    zs: Box<[()]>,
}

fn make_box() -> Box<str> {
    Box::from("abc")
}

fn main() {
    let b: Box<str> = Box::from("hey");
    println!("{} {} {:?}", b, b.len(), b);
    let c: Box<str> = String::from("abc").into_boxed_str();
    println!("{} {} {}", c, c.to_uppercase(), c.starts_with("ab"));
    let s: String = c.clone().into_string();
    println!("{} {} {}", s, c == Box::from("abc"), c.clone().len());
    let i = Ident::new("foo");
    let j = i.clone();
    println!("{} {} {} {} {}", i, j, i == j, i.is("foo"), i.is("r#foo"));
    // (unsized places compared: `*a == *b` of strs and slices)
    let t: &str = "foo";
    println!("{} {} {}", *t == *"foo", *i.sym == *t, *b != *"he");
    let u: &[i32] = &[1, 2];
    let v: Box<[i32]> = vec![1, 2].into_boxed_slice();
    println!("{} {}", *u == *v, *u < *v);
    let w = W { xs: vec!["a".to_string(), "bc".to_string()].into_boxed_slice(), ys: vec![1u16, 2, 3].into_boxed_slice(), s: Box::from("") };
    let w2 = w.clone();
    println!("{:?} {:?}", w, w2);
    let v = V { es: vec![E(1), E(5)].into_boxed_slice(), zs: vec![(), ()].into_boxed_slice() };
    println!("{:?}", v.clone());
    // (a temporary Box compared through `*`: dropped at the statement's end)
    for _ in 0..3 {
        print!("{} ", *make_box() == *"abc");
    }
    println!();
}
