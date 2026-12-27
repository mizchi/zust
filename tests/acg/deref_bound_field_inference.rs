use std::ops::Deref;
struct Guard<T>(T);
impl<T> Deref for Guard<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}
// View gets its target from the bound on R. The field access has to
// follow that bound before the call fixes the element type of paths.
struct View<R>(R);
impl<T, R: Deref<Target = T>> Deref for View<R> {
    type Target = T;
    fn deref(&self) -> &T {
        self.0.deref()
    }
}
struct Node;
impl Node {
    fn fill(&self, out: &mut Vec<Box<[u16]>>) {
        out.push(vec![5u16].into_boxed_slice());
    }
}
struct Root {
    node: Node,
}
fn show(path: &[u16]) {
    println!("{:?}", path);
}
fn main() {
    let view = View(Guard(Root { node: Node }));
    let mut paths = Vec::new();
    view.node.fill(&mut paths);
    for path in paths {
        show(&path);
    }
}
