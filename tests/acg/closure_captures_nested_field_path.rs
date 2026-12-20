// Closures that capture a nested field path by value (edition 2021 captures, jiff's
// `self.ts().add(d).map(|ts| ts.to_zdt(self.inner.time_zone))`): the closure owns only `s.a.x`, so the other
// fields stay usable beside it and are dropped where their owner is, not when the closure is. A method taking
// `self` of a Copy field within the captured path copies it and moves nothing
struct D(&'static str);
impl Drop for D {
    fn drop(&mut self) { println!("drop {}", self.0); }
}
struct A { x: String, y: D, n: i32 }
struct S { a: A, b: D }
struct T { p: (String, D), q: D }

fn take(s: String) -> usize { s.len() }

fn run<F: FnOnce() -> usize>(f: F) -> usize { f() }

fn one() {
    let s = S { a: A { x: "one".to_string(), y: D("one.a.y"), n: 3 }, b: D("one.b") };
    let f = || take(s.a.x);
    println!("y {} n {}", s.a.y.0, s.a.n);
    println!("ran {}", run(f));
    println!("end one");
}

fn three() {
    let t = T { p: ("three".to_string(), D("three.p.1")), q: D("three.q") };
    let f = || t.p.0.into_bytes().len();
    println!("p1 {} q {}", t.p.1 .0, t.q.0);
    println!("ran {}", run(f));
    println!("end three");
}

fn four() {
    let s = S { a: A { x: "four".to_string(), y: D("four.a.y"), n: 5 }, b: D("four.b") };
    let mut v = Vec::new();
    let f = || { v.push(s.a.x); v.len() };
    println!("ran {}", run(f));
    println!("v {:?} y {}", v, s.a.y.0);
    println!("end four");
}

impl S {
    fn five(self) -> Option<usize> {
        Some(1).map(|k| k + take(self.a.x))
    }
}

use std::sync::Arc;
#[derive(Clone, Debug)]
struct Tz { name: Arc<String> }
#[derive(Clone, Copy, Debug)]
struct Ts(i64);
#[derive(Debug)]
struct Inner { ts: Ts, time_zone: Tz }
#[derive(Debug)]
struct Zdt { inner: Inner }
impl Ts {
    fn add(self, d: i64) -> Result<Ts, String> { if d < 0 { Err("neg".into()) } else { Ok(Ts(self.0 + d)) } }
    fn to_zdt(self, tz: Tz) -> Zdt { Zdt { inner: Inner { ts: self, time_zone: tz } } }
}
impl Zdt {
    fn ts(&self) -> Ts { self.inner.ts }
    fn add(self, d: i64) -> Result<Zdt, String> {
        self.ts().add(d).map(|ts| ts.to_zdt(self.inner.time_zone))
    }
}
#[derive(Clone, Copy)]
struct C(u8);
impl C {
    fn consume(self) -> u8 {
        self.0
    }
}
struct Ac {
    c: C,
    text: String,
}
struct Sc {
    a: Ac,
}

fn copied_receiver() {
    let s = Sc { a: Ac { c: C(1), text: "t".to_string() } };
    let f = || {
        let n = s.a.c.consume();
        let _r = &s.a;
        n
    };
    println!("copied {}", f());
    let text = &s.a.text;
    println!("text {text}");
}

fn main() {
    one();
    three();
    four();
    let s = S { a: A { x: "five".to_string(), y: D("five.a.y"), n: 6 }, b: D("five.b") };
    println!("five {:?}", s.five());
    let z = Zdt { inner: Inner { ts: Ts(1), time_zone: Tz { name: Arc::new("UTC".into()) } } };
    let z2 = z.add(5).unwrap();
    println!("{:?}", z2);
    let z3 = z2.add(-1);
    println!("{:?}", z3);
    copied_receiver();
}
