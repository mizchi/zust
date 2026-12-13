trait Foo { fn go(&self) -> u8; fn name(&self) -> &'static str { "foo" } }
impl Foo for fn() -> u8 { fn go(&self) -> u8 { self() } }
impl Foo for fn(u8) -> u8 { fn go(&self) -> u8 { self(4) + 1 } fn name(&self) -> &'static str { "one" } }
fn ex() -> u8 { 7 }
fn inc(x: u8) -> u8 { x + 1 }
fn main() {
    let p: fn() -> u8 = ex;
    let q: fn(u8) -> u8 = inc;
    let v: Vec<&dyn Foo> = vec![&p, &q];
    for x in &v { println!("{} {}", x.go(), x.name()); }
    let b: Box<dyn Foo> = Box::new(q);
    println!("{} {}", b.go(), Foo::go(&p));
}
