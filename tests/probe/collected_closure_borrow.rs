struct Scope<'a>(&'a u32);
struct Field<'a> {
    node: &'a Node<'a>,
    matches: bool,
    label: Option<&'a u32>,
}

struct Defaults<'a> {
    label: Option<&'a u32>,
}

enum Node<'a> {
    Value(&'a u32),
    Link(Box<Node<'a>>),
}

fn value(node: &Node<'_>) -> u32 {
    match node {
        Node::Value(value) => **value,
        Node::Link(next) => value(next),
    }
}

fn field<'a>(node: &'a Node<'a>, scope: &Scope<'a>) -> Result<Field<'a>, ()> {
    Ok(Field { node, matches: value(node) > *scope.0, label: None })
}

fn fields<'a>(nodes: &'a [Node<'a>], limit: &'a u32) -> Result<Vec<Field<'a>>, ()> {
    let scope = Scope(limit);
    let defaults = Defaults { label: Some(limit) };
    let fields = nodes.iter().map(|node| {
        let mut item = field(node, &scope)?;
        item.label.clone_from(&defaults.label);
        Ok(item)
    }).collect::<Result<_, ()>>()?;
    Ok(fields)
}

fn main() {
    let nodes = [Node::Link(Box::new(Node::Value(&3))), Node::Value(&5)];
    let fields = fields(&nodes, &4).unwrap();
    assert_eq!((value(fields[0].node), fields[0].matches, fields[0].label), (3, false, Some(&4)));
    assert_eq!((value(fields[1].node), fields[1].matches, fields[1].label), (5, true, Some(&4)));
}
