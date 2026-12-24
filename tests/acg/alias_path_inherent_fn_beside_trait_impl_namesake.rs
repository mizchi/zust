// `Alias::new()` of an alias whose type has a trait impl with an associated `new` of another arity: the aliased
// type's inherent fn, as rustc's path lookup takes inherent items first (bindgen's `ItemSet::new()` with
// `type ItemSet = BTreeSet<ItemId>` beside `impl TraversalStorage for ItemSet { fn new(ctx) -> Self }`)
use std::collections::BTreeSet;
struct Ctx(u8);
type ItemSet = BTreeSet<u32>;
trait Storage<'ctx> {
    fn new(ctx: &'ctx Ctx) -> Self;
    fn add(&mut self, item: u32) -> bool;
}
impl<'ctx> Storage<'ctx> for ItemSet {
    fn new(_: &'ctx Ctx) -> Self {
        ItemSet::new()
    }
    fn add(&mut self, item: u32) -> bool {
        self.insert(item)
    }
}
#[derive(Debug)]
struct Wrap<T>(Vec<T>);
impl<T> Wrap<T> {
    fn new() -> Self {
        Wrap(Vec::new())
    }
}
type Bytes = Wrap<u8>;
trait Make {
    fn new(first: u8) -> Self;
}
impl Make for Bytes {
    fn new(first: u8) -> Self {
        let mut w = Bytes::new();
        w.0.push(first);
        w
    }
}
struct Module {
    children: ItemSet,
}
impl Module {
    fn new() -> Self {
        Module { children: ItemSet::new() }
    }
}
fn fill<'c, S: Storage<'c>>(ctx: &'c Ctx) -> S {
    let mut s = S::new(ctx);
    s.add(ctx.0 as u32);
    s
}
fn main() {
    let mut m = Module::new();
    m.children.insert(1);
    let c = Ctx(5);
    let s: ItemSet = fill(&c);
    let t = <ItemSet as Storage>::new(&c);
    println!("{:?} {:?} {:?}", m.children, s, t);
    let b = <Bytes as Make>::new(7);
    let e = Bytes::new();
    println!("{:?} {:?}", b, e);
}
