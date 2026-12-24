trait Family<T> {
    type Children;
}

struct Tree<F: Family<Self>> {
    children: F::Children,
    value: u32,
}

struct Heap;
impl<T> Family<T> for Heap {
    type Children = Vec<T>;
}

fn main() {
    let leaf = Tree::<Heap> { children: Vec::new(), value: 35 };
    let root = Tree::<Heap> { children: vec![leaf], value: 7 };
    println!("{}", root.value + root.children[0].value);
}
