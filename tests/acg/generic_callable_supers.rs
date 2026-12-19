// Part 237: calls through a program's trait with type parameters whose supertrait is a Fn trait over them (its
// objects, with auto traits too, and the parameters it bounds), trait objects of Fn traits over a type's or a
// callee's parameters inferred from the closures coerced to them, and `From::from` of a value already of the type
use std::fmt::Debug;

trait Cb<T>: Fn(T) -> T {}
impl<T, F: Fn(T) -> T> Cb<T> for F {}

trait Sink<T>: FnMut(T) {}
impl<T, F: FnMut(T)> Sink<T> for F {}

fn run(c: &dyn Cb<u8>) -> u8 {
    c(3)
}

fn run_send(c: &(dyn Cb<u16> + Send + Sync)) -> u16 {
    c(7) + 1
}

fn bound<C: Cb<u32>>(c: C) -> u32 {
    c(5) + 1
}

fn feed(s: &mut dyn Sink<i32>, n: i32) {
    for i in 0..n {
        s(i);
    }
}

struct H<T> {
    f: Box<dyn Fn(T) -> T>,
}

impl<T: Copy> H<T> {
    fn go(&self, x: T) -> T {
        (self.f)(x)
    }
}

struct C<T> {
    f: Box<dyn Cb<T>>,
}

impl<T: Copy> C<T> {
    fn go(&self, x: T) -> T {
        (self.f)(x)
    }
}

fn mk<T>(f: Box<dyn Fn(T) -> T>) -> H<T> {
    H { f }
}

fn pass<T>(f: Box<dyn Fn(T) -> T>) -> Box<dyn Fn(T) -> T> {
    f
}

fn first<T: Debug>(f: &dyn Fn(T) -> T, x: T) -> String {
    format!("{:?}", f(x))
}

fn wait<T, F: FnOnce() -> T>(f: F) -> F::Output {
    From::from(f())
}

fn same<T>(x: T) -> T {
    From::from(x)
}

fn made<T, F: FnOnce() -> T>(f: F) -> T {
    From::from(f())
}

fn main() {
    // (an object of a trait with parameters whose supertrait is a Fn trait over them: called as that Fn bound)
    println!("{} {} {}", run(&|x| x + 1), run_send(&|x| x * 2), bound(|x| x * 2));
    let mut seen = Vec::new();
    feed(&mut |x| seen.push(x), 3);
    println!("{:?}", seen);
    // (a type's object field: its parameter from the closure's annotation)
    let h = H { f: Box::new(|x: i64| x - 1) };
    let k = C { f: Box::new(|x: i64| x * 10) };
    println!("{} {} {}", h.go(10), k.go(4), (h.f)(100));
    let g: Box<dyn Cb<i64>> = Box::new(|x| x - 2);
    println!("{}", g(10));
    // (a callee's: from the closure given)
    let m = mk(Box::new(|x: i64| x + 1));
    let p = pass(Box::new(|s: String| s + "!"));
    println!("{} {} {}", m.go(1), p(String::from("hi")), first(&|x: u8| x / 2, 9));
    // (`From::from` of a value of the type itself: the identity, a unit too)
    wait(|| ());
    println!("{} {} {}", wait(|| 5u8), same(6u16), made(|| "seven"));
}
