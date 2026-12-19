// Part 236: `F::Output` of a parameter bounded by a Fn trait, calls through a program's trait whose supertrait is a
// Fn trait (a parameter it bounds, its object, a supertrait of a supertrait), the closures they take inferred by
// that Fn bound, an object whose bindings its supertraits imply, literals typed by a parameter's Fn bound, and
// callees called through the guard of a cell or a lock
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Mutex, RwLock};

fn wait<T, F: FnOnce() -> T>(f: F) -> F::Output {
    f()
}

fn wait_where<T, F>(f: F) -> F::Output
where
    F: FnOnce() -> T,
{
    f()
}

fn apply<F: FnOnce(u8) -> u8>(f: F) -> F::Output {
    f(2)
}

fn shown<T: std::fmt::Display, F: Fn(u8) -> T>(f: F) -> String {
    let v: F::Output = f(4);
    format!("<{}>", v)
}

fn triple(x: u8) -> u8 {
    x * 3
}

trait Callback: Fn(u8) -> u8 {}
impl<F: Fn(u8) -> u8> Callback for F {}

trait Handler: Fn(u32) -> u32 {
    fn name(&self) -> &'static str {
        "h"
    }
    fn twice(&self, x: u32) -> u32 {
        self(self(x))
    }
}
impl<F: Fn(u32) -> u32> Handler for F {}

trait Sink: FnMut(i32) {}
impl<F: FnMut(i32)> Sink for F {}

trait Logged: Callback + Send {}
impl<F: Callback + Send> Logged for F {}

trait Op: Fn(i64) -> i64 {}
impl<F: Fn(i64) -> i64> Op for F {}

struct Holder {
    cb: Box<dyn Callback>,
}

fn run<C: Callback>(c: C) -> u8 {
    c(4)
}

fn run_dyn(c: &dyn Callback) -> u8 {
    c(5)
}

fn feed(s: &mut dyn Sink) {
    for i in 0..3 {
        s(i);
    }
}

fn logged(c: &dyn Logged) -> u8 {
    c(7)
}

fn op_generic<O: Op>(o: O, v: i64) -> i64 {
    o(v)
}

fn op_impl(o: impl Op, v: i64) -> i64 {
    o(v)
}

fn op_dyn(o: &dyn Op, v: i64) -> i64 {
    o(v)
}

trait Bar {
    type Out;
}
trait Foo: Bar<Out = ()> {}
struct S;
impl Bar for S {
    type Out = ();
}
impl Foo for S {}

fn implied(x: &dyn Foo<Out = ()>) -> u8 {
    let _plain: &dyn Foo = x;
    1
}

// (a call through a parameter's Fn bound gives its argument the bound's type: the range's literals are usize)
fn labels<F: Fn(usize) -> String>(f: F) -> Vec<F::Output> {
    (0..3).map(|i| f(i)).collect()
}

// (a callee behind a cell's or a lock's guard is called through it)
struct Button {
    on_click: RefCell<Box<dyn FnMut(u32) -> u32>>,
}

impl Button {
    fn click(&self, x: u32) -> u32 {
        (self.on_click.borrow_mut())(x)
    }
}

fn main() {
    let x: i32 = wait(|| 5);
    println!("{} {} {}", x, wait_where(|| 6u16), apply(triple) + apply(|x| x + 1));
    println!("{}", shown(|x| x as u32 + 1));

    let h = Holder { cb: Box::new(|x| x + 1) };
    println!("{} {} {}", (h.cb)(4), run(|x| x * 2), run_dyn(&|x| x * 3));

    let hs: Vec<Box<dyn Handler>> = vec![Box::new(|x| x + 1), Box::new(|x| x * 3)];
    for h in &hs {
        println!("{} {} {}", h.name(), h(2), h.twice(2));
    }
    let total: u32 = hs.iter().map(|h| h(10)).sum();
    println!("{}", total);

    let mut acc = Vec::new();
    {
        let mut push = |x: i32| acc.push(x * 10);
        feed(&mut push);
    }
    println!("{:?} {}", acc, logged(&|x| x + 3));

    let k = 5;
    let m = 6;
    let n = 7;
    println!("{} {} {}", op_generic(move |x| x + k, 1), op_impl(move |x| x * m, 2), op_dyn(&move |x| x - n, 3));
    println!("{}", implied(&S));

    println!("{:?}", labels(|i| format!("#{}", i)));
    let mut clicks = 0;
    let b = Button { on_click: RefCell::new(Box::new(move |x| {
        clicks += x;
        clicks
    })) };
    b.click(2);
    let shared: Rc<RefCell<Box<dyn FnMut(i32) -> i32>>> = Rc::new(RefCell::new(Box::new(|x| x * 2)));
    let other = shared.clone();
    let doubled = (other.borrow_mut())(21);
    let m: Mutex<Box<dyn FnMut() -> i32 + Send>> = Mutex::new(Box::new(|| 9));
    let r: RwLock<Box<dyn Fn(u8) -> u8>> = RwLock::new(Box::new(|x| x + 1));
    println!("{} {} {} {}", b.click(3), doubled, (m.lock().unwrap())(), (r.read().unwrap())(4));
}
