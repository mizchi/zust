// A clone of a closure, a fn item or a fn pointer has the callable's type, for a method of a program's trait
// implemented for it (a bool's impl of the trait is not it)
use std::future::Future;

trait Handler {
    fn go(self) -> &'static str;
}

impl<F: Fn() -> u8> Handler for F {
    fn go(self) -> &'static str {
        "closure"
    }
}

impl Handler for bool {
    fn go(self) -> &'static str {
        "bool"
    }
}

trait Num {
    fn num(self) -> u32;
}

impl<F: Fn(u32) -> u32> Num for F {
    fn num(self) -> u32 {
        self(10)
    }
}

trait Call<T> {
    fn call(self, req: u32) -> String;
}

impl<F, Fut> Call<()> for F
where
    F: FnOnce() -> Fut + Clone + 'static,
    Fut: Future,
{
    fn call(self, req: u32) -> String {
        let _f = self();
        format!("{}", req)
    }
}

fn plus(x: u32) -> u32 {
    x + 1
}

fn twice<H: Call<()> + Clone>(h: H) -> String {
    format!("{} {}", h.clone().call(1), h.call(2))
}

fn main() {
    let h = || 5u8;
    let h2 = h.clone();
    println!("{} {}", h2.go(), h2());
    let f = plus;
    let f2 = f.clone();
    println!("{}", f2.num());
    let p: fn(u32) -> u32 = plus;
    let p2 = p.clone();
    println!("{} {}", p2.num(), p2(1));
    let a = || async { 5u8 };
    let c = a.clone();
    println!("{}", Call::call(c, 3));
    println!("{}", a.clone().call(4));
    println!("{}", twice(a));
}
