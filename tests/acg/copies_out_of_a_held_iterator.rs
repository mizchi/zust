// What is copied out of an iterator held in a local, or out of a reference passed to a function that stores it, does
// not borrow the collection it was read from
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

fn missing<'a>(s: &'a str) -> Result<Vec<&'a str>, String> {
    let defined: HashSet<&'a str> = ["a", "b"].into_iter().collect();
    let called: BTreeSet<&'a str> = s.split(' ').collect();
    let called: HashSet<&'a str> = called.iter().copied().collect();
    let left = called.difference(&defined);
    let mut v: Vec<&'a str> = left.cloned().collect();
    v.sort();
    Ok(v)
}

fn sorted<'a>(s: &'a str) -> BTreeSet<&'a str> {
    let words: Vec<&'a str> = s.split(' ').collect();
    words.iter().cloned().collect()
}

fn pairs<'a>(s: &'a str) -> Vec<(usize, &'a str)> {
    let words: Vec<&'a str> = s.split(' ').collect();
    let it = words.iter().rev();
    let copies = it.copied().enumerate();
    copies.filter(|p| p.0 < words.len()).collect()
}

fn mapped<'a>(s: &'a str) -> Vec<&'a str> {
    let words: Vec<&'a str> = s.split(' ').collect();
    let it = words.iter();
    it.map(|w| *w).collect()
}

fn extended<'a>(s: &'a str) -> (Vec<&'a str>, HashMap<&'a str, usize>) {
    let mut words: Vec<&'a str> = s.split(' ').collect();
    let sizes: HashMap<&'a str, usize> = words.iter().map(|w| (*w, w.len())).collect();
    let (mut v, mut m) = (Vec::new(), HashMap::new());
    v.extend(words.iter().cloned());
    v.extend(&words);
    m.extend(&sizes);
    words.clear();
    (v, m)
}

struct Stack<T> {
    cache: Vec<T>,
    popped: Vec<T>,
}

impl<T: Clone> Stack<T> {
    fn restore(&mut self, from: usize) -> usize {
        let recovered = self.popped.drain(from..);
        self.cache.extend(recovered.rev());
        self.popped.len()
    }
}

#[derive(Debug)]
enum Token<'i, R> {
    Start { end: usize },
    End { rule: R, tag: Option<&'i str> },
}

struct Node<'i, R> {
    rule: R,
    tag: Option<&'i str>,
    children: Vec<Node<'i, R>>,
}

struct Builder<'i, R> {
    input: &'i str,
    nodes: Vec<Node<'i, R>>,
}

struct Pairs<'i, R> {
    queue: Rc<Vec<Token<'i, R>>>,
    input: &'i str,
}

fn push_node<'i, R: Copy>(queue: &mut Vec<Token<'i, R>>, input: &'i str, node: &Node<'i, R>) {
    queue.push(Token::Start { end: input.len() });
    for child in &node.children {
        push_node(queue, input, child);
    }
    queue.push(Token::End { rule: node.rule, tag: node.tag });
}

fn new<'i, R>(queue: Rc<Vec<Token<'i, R>>>, input: &'i str) -> Pairs<'i, R> {
    Pairs { queue, input }
}

impl<'i, R: Copy> Builder<'i, R> {
    fn build(self) -> Pairs<'i, R> {
        let mut queue = Vec::new();
        for node in &self.nodes {
            push_node(&mut queue, self.input, node);
        }
        new(Rc::new(queue), self.input)
    }
}

fn main() {
    println!("{:?}", missing("d a c b"));
    println!("{:?} {:?} {:?}", sorted("b a"), pairs("x y z"), mapped("p q"));
    let (v, m) = extended("one three");
    println!("{v:?} {} {}", m["one"], m["three"]);
    let mut st = Stack { cache: vec!["a"], popped: vec!["b", "c", "d"] };
    println!("{} {:?}", st.restore(1), st.cache);
    let child = Node { rule: 2u8, tag: None, children: vec![] };
    let p = Builder { input: "hello", nodes: vec![Node { rule: 1, tag: Some("t"), children: vec![child] }] }.build();
    println!("{} {:?}", p.input, p.queue);
}
