// `&Rc<U>` / `&Arc<U>` deref-coerce to `&U`: for a parameter of a known type (`total(&rc)`, `let b: &Vec<i32> = &rc`),
// and for a `&P` parameter whose type parameters are solved from U (`Vec::clone(&rc)`, proc-macro2's rcvec.rs
// `Vec::clone(&self.inner)`). A `&T` parameter takes the Rc itself (T = Rc<U>): no coercion.
use std::fmt::Debug;
use std::rc::Rc;
use std::sync::Arc;

fn total(v: &Vec<i32>) -> i32 {
    v.iter().sum()
}

fn first<T: Clone>(v: &Vec<T>) -> T {
    v[0].clone()
}

fn show<T: Debug>(x: &T) -> String {
    format!("{:?}", x)
}

struct RcVec<T> {
    inner: Rc<Vec<T>>,
}

impl<T: Clone> RcVec<T> {
    fn make_owned(&self) -> Vec<T> {
        Vec::clone(&self.inner)
    }

    fn len(&self) -> usize {
        Vec::len(&self.inner)
    }
}

fn main() {
    let rc = Rc::new(vec![1, 2, 3]);
    let a = total(&rc);
    let b: &Vec<i32> = &rc;
    let c = Vec::clone(&rc);
    let f = first(&rc);
    println!("{} {} {:?} {} {}", a, b.len(), c, f, show(&rc));

    let s = Rc::new(String::from("hi"));
    let t = String::clone(&s);
    let n: &str = &s;
    println!("{} {} {}", t, n, Rc::strong_count(&s));

    let ar = Arc::new(vec![String::from("x"), String::from("y")]);
    let d = Vec::clone(&ar);
    println!("{:?} {} {}", d, first(&ar), Arc::strong_count(&ar));

    let v = RcVec { inner: Rc::new(vec![7u8, 8]) };
    let owned = v.make_owned();
    println!("{:?} {} {}", owned, v.len(), Rc::strong_count(&v.inner));
}
