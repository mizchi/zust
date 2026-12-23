#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Node {
    Leaf(u8),
    Branch(&'static [Node]),
}
static KIDS: [Node; 2] = [Node::Leaf(1), Node::Leaf(2)];
static OTHERS: [Node; 2] = [Node::Leaf(1), Node::Leaf(3)];
static A: [Node; 1] = [Node::Branch(&KIDS)];
static B: [Node; 1] = [Node::Branch(&OTHERS)];
fn main() {
    let a = Node::Branch(&KIDS);
    let b = Node::Branch(&KIDS);
    println!("{} {}", a == b, Node::Leaf(1) == Node::Leaf(2));
    println!(
        "{} {} {}",
        A[..] != B[..],
        Node::Branch(&A) < Node::Branch(&B),
        A[..] == A[..]
    );
}
