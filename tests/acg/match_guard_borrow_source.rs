struct Signature {
    input: Node,
    clause: u8,
}

enum Node {
    Path(Vec<String>),
    Other,
}

impl Signature {
    fn receiver(&self) -> Option<&Node> {
        Some(&self.input)
    }
}

fn set_clause(sig: &mut Signature) {
    let bounds: &[u8] = match sig.receiver() {
        Some(Node::Path(items)) if items.last().unwrap() == "Arc" => &[1],
        _ => &[2],
    };
    sig.clause = 0;
    sig.clause = bounds[0];
}

fn main() {
    let mut sig = Signature {
        input: Node::Path(vec![String::from("Arc")]),
        clause: 0,
    };
    set_clause(&mut sig);
    assert_eq!(sig.clause, 1);

    sig.input = Node::Other;
    set_clause(&mut sig);
    assert_eq!(sig.clause, 2);
}
