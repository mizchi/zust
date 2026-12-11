// A program's `w.clone()` of a generic type with no Clone that derefs to one that has it: rustc's probe goes on to
// the target, so the clone is the target's (`Vec<i32>`), not a `Guard<Vec<i32>>`, and the clone sorts and pushes as one
use std::ops::Deref;
use std::sync::Mutex;

struct Guard<T> {
    v: T,
}

impl<T> Deref for Guard<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.v
    }
}

struct Lock<'a, T> {
    r: &'a T,
}

impl<'a, T> Deref for Lock<'a, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.r
    }
}

fn mk() -> Guard<Vec<i32>> {
    Guard { v: vec![3, 1, 2] }
}

fn main() {
    let g = mk();
    let mut v = g.clone();
    v.sort();
    v.push(4);
    println!("{:?} {}", v, g.len());

    let mut w = mk().clone();
    w.push(0);
    println!("{:?}", w);

    let m = Mutex::new(vec![9, 8]);
    let held = m.lock().unwrap();
    let l = Lock { r: &*held };
    let mut c = l.clone();
    c.sort();
    println!("{:?} {:?}", c, *l);
}
