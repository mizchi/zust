struct Tail;
impl PartialEq for Tail {
    fn eq(&self, _: &Self) -> bool {
        panic!("unreachable")
    }
}
#[derive(PartialEq)]
enum Node {
    Leaf(u8),
    Branch(&'static [Node], Tail),
}
static LEFT: [Node; 1] = [Node::Leaf(1)];
static RIGHT: [Node; 1] = [Node::Leaf(2)];
fn main() {
    println!(
        "{}",
        Node::Branch(&LEFT, Tail) == Node::Branch(&RIGHT, Tail)
    );
}
