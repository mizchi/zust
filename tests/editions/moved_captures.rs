// A closure holds by value what its body moves out of a box or a field: `b.eat()` of a `b: Box<S>`, a method of a
// `self: Box<Self>`, `for x in b.into_iter()`. Every value is dropped once, and where rustc drops it
struct D(u8);
impl Drop for D {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
struct S(Vec<D>);
trait Run {
    fn run(self: Box<Self>) -> usize;
    fn go(self) -> usize;
}
impl Run for S {
    fn run(self: Box<Self>) -> usize {
        self.0.len() + 10
    }
    fn go(self) -> usize {
        self.0.len() + 20
    }
}
impl S {
    fn eat(self) -> usize {
        self.0.len()
    }
    fn look(&self) -> usize {
        self.0.len()
    }
    fn whole(self: Box<Self>) -> usize {
        self.0.len() + 30
    }
}
struct W {
    inner: Box<S>,
    other: S,
    n: u8,
}
#[derive(Clone, Copy)]
struct C(u8);
impl C {
    fn eat(self) -> u8 {
        self.0
    }
    fn whole(self: Box<Self>) -> u8 {
        self.0 + 1
    }
}
fn s(n: u8) -> S {
    S(vec![D(n)])
}
fn once<R>(f: impl FnOnce() -> R) -> R {
    f()
}
fn twice<R>(f: impl Fn() -> R) -> R {
    f();
    f()
}

// a field of numbers is copied into the closure, whatever is beside it
struct Mixed<T> {
    a: [u8; 2],
    n: usize,
    rc: std::rc::Rc<u8>,
    t: T,
}
fn sum_of(m: &Mixed<S>) -> impl Fn() -> u8 {
    let a = m.a;
    move || a.into_iter().sum::<u8>()
}
fn count_of<T>(m: Mixed<T>) -> usize {
    let f = move || m.a.into_iter().count();
    f() + f()
}
fn sent<T>(m: Mixed<T>) -> usize {
    std::thread::spawn(move || {
        let n = m.n;
        n + 1
    })
    .join()
    .unwrap()
}
// two of its numbers: what is beside them stays here
fn both_sent<T>(m: Mixed<T>) -> (usize, usize) {
    let rc = m.rc.clone();
    let n = std::thread::spawn(move || m.n + m.a[0] as usize).join().unwrap();
    (n, std::rc::Rc::strong_count(&rc))
}

fn main() {
    // a method of the box's value, and one of the box
    let m = Mixed { a: [1, 2], n: 3, rc: std::rc::Rc::new(4), t: s(0) };
    println!("sum {} {}", twice(sum_of(&m)), m.rc);
    println!("count {}", count_of(m));
    println!("sent {}", sent(Mixed { a: [1, 2], n: 3, rc: std::rc::Rc::new(4), t: s(0) }));
    println!("sent {:?}", both_sent(Mixed { a: [1, 2], n: 3, rc: std::rc::Rc::new(4), t: s(0) }));
    let b = Box::new(s(1));
    println!("eat {}", once(|| b.eat()));
    let b = Box::new(s(2));
    println!("whole {}", once(|| b.whole()));
    let b = Box::new(s(3));
    println!("run {}", once(move || b.run()));
    let b = Box::new(s(4));
    println!("go {}", once(|| b.go()));
    // a `Copy` value is copied out of its box, but a `self: Box<Self>` takes the box
    let b = Box::new(C(5));
    println!("copied {} {}", twice(|| b.eat()), b.0);
    println!("whole {}", once(|| b.whole()));
    // a field of a box takes the box, and one through a box within a struct that box alone
    let b = Box::new((s(6), 1));
    println!("field {}", once(|| b.0.eat()));
    let w = W { inner: Box::new(s(7)), other: s(8), n: 9 };
    println!("inner {}", once(|| w.inner.0.into_iter().map(|d| d.0).sum::<u8>()));
    println!("other {} {}", w.other.look(), w.n);
    // loops over a box's value
    let b = Box::new(vec![D(10), D(11)]);
    let f = || {
        let mut n = 0;
        for d in b.into_iter() {
            n += d.0;
        }
        n
    };
    println!("loop {}", f());
    let b = Box::new((vec![D(12), D(13)], 14));
    for d in b.0 {
        println!("of field {}", d.0);
        if d.0 == 12 {
            break;
        }
    }
    let w = W { inner: Box::new(s(15)), other: s(16), n: 17 };
    once(|| {
        for d in w.other.0 {
            println!("captured {}", d.0);
        }
    });
    println!("inner {} {}", w.inner.look(), w.n);
    // a box of an iterator is an iterator, one of an `Option` its value
    let b = Box::new(vec![D(18), D(19)].into_iter());
    println!("rest {}", b.into_iter().skip(1).map(|d| d.0).sum::<u8>());
    let b = Box::new(Some(D(20)));
    for d in b.into_iter() {
        println!("some {}", d.0);
    }
    // the box's value is moved whichever way the loop is written
    let b: Box<[D; 2]> = Box::new([D(21), D(22)]);
    for d in b.iter() {
        println!("seen {}", d.0);
    }
}
