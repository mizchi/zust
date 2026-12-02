// A Vec's index by an associated const of the program's index type (regex-automata's `self.states[StateID::ZERO]`)
#[derive(Clone, Copy, Debug, PartialEq)]
struct StateID(u32);
impl StateID {
    const ZERO: StateID = StateID(0);
    fn as_usize(self) -> usize {
        self.0 as usize
    }
}
impl<T> core::ops::Index<StateID> for Vec<T> {
    type Output = T;
    fn index(&self, i: StateID) -> &T {
        &self[i.as_usize()]
    }
}
impl<T> core::ops::Index<StateID> for [T] {
    type Output = T;
    fn index(&self, i: StateID) -> &T {
        &self[i.as_usize()]
    }
}
struct Frame<'a> {
    s: &'a String,
}
impl<'a> Frame<'a> {
    fn new(s: &'a String) -> Frame<'a> {
        Frame { s }
    }
}
struct Trie {
    states: Vec<String>,
}
impl Trie {
    fn first(&self) -> usize {
        let f = Frame::new(&self.states[StateID::ZERO]);
        f.s.len()
    }
}
fn main() {
    let t = Trie { states: vec!["abc".to_string()] };
    println!("{} {}", t.first(), t.states[StateID(0)]);
}
