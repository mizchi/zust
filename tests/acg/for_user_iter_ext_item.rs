#[derive(Clone, Copy, Debug, PartialEq)]
struct StateID(usize);
struct WithStateIDIter<I> { it: I, n: usize }
impl<I: Iterator + ExactSizeIterator> WithStateIDIter<I> {
    fn new(it: I) -> WithStateIDIter<I> { WithStateIDIter { it, n: 0 } }
}
impl<I: Iterator + ExactSizeIterator> Iterator for WithStateIDIter<I> {
    type Item = (StateID, I::Item);
    fn next(&mut self) -> Option<(StateID, I::Item)> {
        let item = self.it.next()?;
        let id = StateID(self.n);
        self.n += 1;
        Some((id, item))
    }
}
trait IteratorIndexExt: Iterator {
    fn with_state_ids(self) -> WithStateIDIter<Self> where Self: Sized + ExactSizeIterator { WithStateIDIter::new(self) }
}
impl<I: Iterator> IteratorIndexExt for I {}
enum State { Empty { next: StateID }, Other }
fn main() {
    let states = vec![State::Empty { next: StateID(5) }, State::Other, State::Empty { next: StateID(7) }];
    let mut empties = vec![];
    for (sid, state) in states.iter().with_state_ids() {
        match *state {
            State::Empty { next } => empties.push((sid, next)),
            State::Other => {}
        }
    }
    for &(a, b) in empties.iter() { println!("{:?} {:?}", a, b); }
}
