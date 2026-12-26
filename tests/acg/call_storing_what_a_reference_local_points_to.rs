// A call storing into a `&mut` argument what another argument's referent holds, given a reference local (pest's
// PairsBuilder: `for node in &self.nodes { push_node(&mut queue, self.input, node) }`): the queue holds what the nodes
// hold, not the loan of self.nodes, so it is returned after self is dropped.
struct Node<'i> {
    start: usize,
    tag: Option<&'i str>,
    children: Vec<Node<'i>>,
}

struct Builder<'i> {
    input: &'i str,
    nodes: Vec<Node<'i>>,
}

enum Token<'i> {
    Start { pos: usize },
    End { tag: Option<&'i str> },
}

fn push_node<'i>(queue: &mut Vec<Token<'i>>, input: &'i str, node: &Node<'i>) {
    queue.push(Token::Start { pos: node.start + input.len() });
    for child in &node.children {
        push_node(queue, input, child);
    }
    queue.push(Token::End { tag: node.tag });
}

impl<'i> Builder<'i> {
    fn build(self) -> (Vec<Token<'i>>, &'i str) {
        let mut queue = Vec::new();
        for node in &self.nodes {
            push_node(&mut queue, self.input, node);
        }
        (queue, self.input)
    }
}

fn main() {
    let leaf = Node { start: 2, tag: None, children: vec![] };
    let b = Builder { input: "abc", nodes: vec![Node { start: 1, tag: Some("t"), children: vec![leaf] }] };
    let (q, s) = b.build();
    for t in &q {
        match t {
            Token::Start { pos } => print!("S{} ", pos),
            Token::End { tag } => print!("E{:?} ", tag),
        }
    }
    println!("{}", s);
}
