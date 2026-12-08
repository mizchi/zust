enum Node {
    Array { elem: Box<Node> },
    Slice { elem: Box<Node> },
    Leaf,
}

fn strip(node: &Node) -> &Node { node }

fn check(nodes: &[(u32, u32, Node)]) -> Option<bool> {
    let elements = nodes.iter().enumerate()
        .map(|(index, (_, _, node))| match strip(node) {
            Node::Array { elem } => Some(&**elem),
            Node::Slice { elem } if index + 1 == nodes.len() => Some(&**elem),
            Node::Slice { .. } => None,
            node => Some(node),
        })
        .collect::<Option<Vec<_>>>()?;
    Some(elements.iter().all(|node| is_leaf(node)))
}

fn is_leaf(node: &Node) -> bool { matches!(node, Node::Leaf) }

fn main() {
    let only_leaves = [(0, 0, Node::Array { elem: Box::new(Node::Leaf) }), (0, 0, Node::Leaf)];
    assert_eq!(check(&only_leaves), Some(true));
    let slice = [(0, 0, Node::Slice { elem: Box::new(Node::Leaf) }), (0, 0, Node::Leaf)];
    assert_eq!(check(&slice), None);
}
