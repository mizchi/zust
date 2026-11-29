// `#[track_caller]` fns and methods: a panic in one (panic!, unwrap, assert_eq!, assert!, an index, a nested one)
// reports where it was called from (checked against rustc; threads, so that each panic is seen)
use std::thread;

struct Checker {
    limit: usize,
}

impl Checker {
    #[track_caller]
    fn check(&self, n: usize) {
        if n > self.limit {
            panic!("{} is over {}", n, self.limit);
        }
    }
}

fn plain(s: &str) {
    if s.is_empty() {
        panic!("plain");
    }
}

#[track_caller]
fn fmt_panic(s: &str) {
    if s.is_empty() {
        panic!("formatted {}", s.len());
    }
}

#[track_caller]
fn lit_panic() {
    panic!("literal");
}

#[track_caller]
fn unwraps(v: Option<u8>) -> u8 {
    v.unwrap()
}

#[track_caller]
fn outer(v: Option<u8>) -> u8 {
    unwraps(v)
}

#[track_caller]
fn asserts(a: u8, b: u8) {
    assert_eq!(a, b);
}

#[track_caller]
fn index(v: &[u8], i: usize) -> u8 {
    v[i]
}

#[track_caller]
fn after_call(v: Option<u8>) {
    let _ = Some(1u8).unwrap();
    plain("x");
    if v.is_none() {
        panic!("after a call");
    }
}

#[track_caller]
fn calls_plain() {
    plain("");
}

trait Check {
    fn check(&self, n: u32);
}

struct Limit(u32);

impl Check for Limit {
    #[track_caller]
    fn check(&self, n: u32) {
        assert!(n <= self.0);
    }
}

#[track_caller]
fn first<T: Copy>(v: &[T]) -> T {
    *v.first().expect("empty slice")
}

#[track_caller]
fn get(v: &Vec<u32>, i: usize) -> u32 {
    v[i]
}

fn main() {
    let c = Checker { limit: 3 };
    let c2 = Checker { limit: 3 };
    c.check(2);
    let _ = thread::spawn(move || { fmt_panic(""); }).join();
    let _ = thread::spawn(move || { lit_panic(); }).join();
    let _ = thread::spawn(move || { unwraps(None); }).join();
    let _ = thread::spawn(move || { outer(None); }).join();
    let _ = thread::spawn(move || { asserts(1, 2); }).join();
    let _ = thread::spawn(move || { index(&[1, 2], 5); }).join();
    let _ = thread::spawn(move || { after_call(None); }).join();
    let _ = thread::spawn(move || { calls_plain(); }).join();
    let _ = thread::spawn(move || { c2.check(9); }).join();
    println!("{}", unwraps(Some(4)));
    let _ = thread::spawn(|| {
        let e: [u8; 0] = [];
        first(&e);
    })
    .join();
    let _ = thread::spawn(|| {
        Limit(3).check(7);
    })
    .join();
    let _ = thread::spawn(|| {
        let v = vec![1, 2];
        get(&v, 4);
    })
    .join();
    println!("{}", first(&[5u8]));
    c.check(10);
}
