// A recursive type through a generic struct whose parameter is behind a pointer: proc-macro2's `TokenStream { inner:
// RcVec<TokenTree> }` with `RcVec<T> { inner: Rc<Vec<T>> }`, where TokenTree holds a Group that holds a TokenStream.
// Whether a generic struct holds its argument by value is read from its own fields (Option's does; Rc's and Vec's
// do not); a type that does hold itself by value is still an error (E0072)
use std::rc::Rc;

#[derive(Clone)]
struct RcVec<T> {
    inner: Rc<Vec<T>>,
}
#[derive(Clone)]
enum TokenTree {
    Group(Group),
    Leaf(u8),
}
#[derive(Clone)]
struct Group {
    stream: TokenStream,
}
#[derive(Clone)]
struct TokenStream {
    inner: RcVec<TokenTree>,
}

// (by value through two of the program's generic structs, then a pointer: no recursion)
struct Pair<T> {
    a: Option<T>,
}
struct Wrap<T> {
    p: Pair<Box<T>>,
}
struct Node {
    w: Wrap<Node>,
    v: u8,
}

fn count(t: &TokenStream) -> usize {
    t.inner.inner.iter().map(|x| match x {
        TokenTree::Group(g) => 1 + count(&g.stream),
        TokenTree::Leaf(_) => 1,
    }).sum()
}

fn main() {
    let leaf = TokenStream { inner: RcVec { inner: Rc::new(vec![TokenTree::Leaf(1), TokenTree::Leaf(2)]) } };
    let outer = TokenStream { inner: RcVec { inner: Rc::new(vec![TokenTree::Group(Group { stream: leaf.clone() }), TokenTree::Leaf(3)]) } };
    println!("{} {}", count(&outer), count(&leaf));
    let n = Node { w: Wrap { p: Pair { a: Some(Box::new(Node { w: Wrap { p: Pair { a: None } }, v: 7 })) } }, v: 1 };
    println!("{} {}", n.v, n.w.p.a.map(|b| b.v).unwrap_or(0));
}
