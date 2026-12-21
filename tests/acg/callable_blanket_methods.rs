use std::future::Future;

trait Plain {
    fn run(self, req: u32) -> String;
}

impl<F: FnOnce() -> R, R: ToString> Plain for F {
    fn run(self, req: u32) -> String {
        format!("plain-{}-{}", self().to_string(), req)
    }
}

trait Async<S> {
    fn run(self, req: u32, s: S) -> String;
}

impl<F: FnOnce() -> Fut, Fut: Future, S> Async<S> for F {
    fn run(self, req: u32, _s: S) -> String {
        format!("async-{}", req)
    }
}

fn main() {
    let h = || 5u8;
    println!("{}", h.run(1));
    println!("{}", (|| 6u8).run(2));
    let a = || async { 5u8 };
    println!("{}", a.run(2, ()));
    println!("{}", (|| async { 5u8 }).run(3, ()));
}
