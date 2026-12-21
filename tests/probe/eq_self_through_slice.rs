#[derive(PartialEq)]
enum Node {
    Leaf(u8),
    Branch(&'static [Node]),
}
static KIDS: [Node; 2] = [Node::Leaf(1), Node::Leaf(2)];
fn main() {
    let a = Node::Branch(&KIDS);
    let b = Node::Branch(&KIDS);
    println!("{} {}", a == b, Node::Leaf(1) == Node::Leaf(2));
}
