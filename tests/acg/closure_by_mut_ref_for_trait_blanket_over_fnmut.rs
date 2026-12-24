// A closure passed by `&mut` for a `&mut T` whose `T: Tracer` has a blanket impl for `F: FnMut(ItemId, EdgeKind)`:
// the blanket's inputs type the closure's parameters (bindgen's `item.trace(ctx, &mut |sub_item: ItemId, _| ..)`)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ItemId(usize);
#[derive(Clone, Copy, Debug)]
enum EdgeKind {
    Generic,
    Field,
}
trait Tracer {
    fn visit_kind(&mut self, item: ItemId, kind: EdgeKind);
}
impl<F> Tracer for F
where
    F: FnMut(ItemId, EdgeKind),
{
    fn visit_kind(&mut self, item: ItemId, kind: EdgeKind) {
        (*self)(item, kind)
    }
}
trait Trace {
    type Extra;
    fn trace<T>(&self, tracer: &mut T, extra: &Self::Extra)
    where
        T: Tracer;
}
impl Trace for ItemId {
    type Extra = ();
    fn trace<T>(&self, tracer: &mut T, _: &())
    where
        T: Tracer,
    {
        tracer.visit_kind(ItemId(self.0 + 1), EdgeKind::Generic);
        tracer.visit_kind(ItemId(self.0 + 2), EdgeKind::Field);
    }
}
fn visit_all<T: Tracer>(t: &mut T) {
    t.visit_kind(ItemId(7), EdgeKind::Field);
}
fn main() {
    let item = ItemId(1);
    let mut a = vec![item];
    item.trace(&mut |s, _| a.push(s), &());
    let mut b = vec![];
    item.trace(&mut |s: ItemId, _| b.push(s.0), &());
    let mut c: Vec<EdgeKind> = vec![];
    item.trace(&mut |s: ItemId, k| { c.push(k); let _ = s; }, &());
    let mut d: Vec<ItemId> = vec![];
    visit_all(&mut |s, _| d.push(s));
    println!("{:?} {:?} {:?} {:?}", a, b, c, d);
}
