// A program's trait with a by-value `call` implemented for closures returning futures, where the impl's bounds
// include `F: 'static`: its parameters from the closure, by method syntax and by path
use std::future::Future;

trait Service<T, S> {
    fn call(self, req: u32, s: S) -> String;
}

impl<F, Fut, Res, S> Service<((),), S> for F
where
    F: FnOnce() -> Fut + Clone + 'static,
    Fut: Future<Output = Res>,
    Res: ToString,
{
    fn call(self, req: u32, _s: S) -> String {
        let _f = self();
        format!("svc-{}", req)
    }
}

fn main() {
    let a = || async { 5u8 };
    println!("{}", a.call(3, ()));
    println!("{}", Service::call(a, 4, ()));
    println!("{}", (|| async { "x" }).call(5, 1u8));
}
