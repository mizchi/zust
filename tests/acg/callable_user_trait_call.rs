// A program's trait with a by-value `call`, implemented for closures and fns: method syntax, a generic body and a
// path call all take the trait's method, which rustc's probe finds by value before `Fn::call(&self)`
trait Handler<T> {
    fn call(self, req: u32) -> String;
}

impl<F, R: ToString> Handler<()> for F
where
    F: FnOnce() -> R,
{
    fn call(self, req: u32) -> String {
        format!("{}-{}", self().to_string(), req)
    }
}

impl<F: FnOnce(u32) -> u32> Handler<u32> for F {
    fn call(self, req: u32) -> String {
        format!("{}", self(req))
    }
}

fn go<H: Handler<T>, T>(h: H) -> String {
    h.call(7)
}

fn plus(x: u32) -> u32 {
    x + 1
}

fn main() {
    let h = || 5u8;
    println!("{}", h.call(1));
    println!("{}", go(|| "x"));
    println!("{}", Handler::call(|| 'c', 2));
    println!("{}", plus.call(1));
    let p: fn(u32) -> u32 = plus;
    println!("{}", p.call(2));
    println!("{}", go(plus));
}
