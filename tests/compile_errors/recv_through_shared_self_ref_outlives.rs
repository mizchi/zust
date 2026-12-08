// A method call through `**r` with r: &mut &Node, Node holding a `&Node` itself: the result still borrows n (`s = &n`),
// which is dropped while q is used (E0597; CodeRabbit on mizchi/zust#1589)
struct Node<'a> { next: Option<&'a Node<'a>>, value: i32 }
impl<'a> Node<'a> { fn get(&self) -> &i32 { &self.value } }
fn main() {
    let q;
    {
        let n = Node { next: None, value: 7 };
        let mut s = &n;
        let r = &mut s;
        q = r.get();
    }
    println!("{}", q);
}
