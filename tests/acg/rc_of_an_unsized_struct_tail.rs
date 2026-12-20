// An `Rc<W<A>>` coerced to an `Rc<W<dyn Tr>>` of a struct whose last field is unsized: the pointer to the value made
// a pair with A's vtable, as a Box's, read through its fields and dropped through the vtable with the last count. An
// `Arc` too, and an array tail to a slice tail (the pair's length).
use std::rc::Rc;
use std::sync::Arc;

trait Tr {
    fn f(&self) -> u32;
}

struct A(u32);

impl Tr for A {
    fn f(&self) -> u32 {
        self.0
    }
}

impl Drop for A {
    fn drop(&mut self) {
        println!("drop A{}", self.0);
    }
}

struct W<T: ?Sized> {
    n: u8,
    t: T,
}

fn mk(k: u32) -> Rc<W<A>> {
    Rc::new(W { n: k as u8, t: A(k * 10) })
}

fn arr() -> Rc<W<[u16; 3]>> {
    Rc::new(W { n: 4, t: [4, 5, 6] })
}

fn arc() -> Arc<W<A>> {
    Arc::new(W { n: 5, t: A(50) })
}

fn total(ws: &[Rc<W<dyn Tr>>]) -> u32 {
    ws.iter().map(|w| w.n as u32 + w.t.f()).sum()
}

fn main() {
    let a: Rc<W<dyn Tr>> = mk(1);
    let b = Rc::new(W { n: 2, t: A(20) }) as Rc<W<A>>;
    let b: Rc<W<dyn Tr>> = b;
    let c = a.clone();
    println!("{} {} {}", a.t.f(), Rc::strong_count(&a), total(&[a.clone(), b.clone(), mk(3)]));
    drop(a);
    println!("{} {}", c.n, Rc::strong_count(&c));
    drop(b);
    let s: Rc<W<[u16]>> = arr();
    let x: Arc<W<dyn Tr>> = arc();
    let y = x.clone();
    println!("{} {:?} {} {} {}", s.n, &s.t, s.t.len(), x.t.f() + y.n as u32, Arc::strong_count(&x));
    println!("end");
}
