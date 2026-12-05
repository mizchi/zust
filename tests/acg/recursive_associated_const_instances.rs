trait Value {
    const NUMBER: u64;
}
struct Zero;
struct One;
struct Leaf;
struct Node<High, Low>(High, Low);

impl Value for Zero {
    const NUMBER: u64 = 0;
}
impl Value for One {
    const NUMBER: u64 = 1;
}
impl Value for Leaf {
    const NUMBER: u64 = 0;
}
impl<High: Value, Low: Value> Value for Node<High, Low> {
    const NUMBER: u64 = Low::NUMBER | High::NUMBER << 1;
}

fn main() {
    type Five = Node<Node<Node<Leaf, One>, Zero>, One>;
    type Two = Node<Node<Leaf, One>, Zero>;
    println!("{} {}", Five::NUMBER, Two::NUMBER);
}
