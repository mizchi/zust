// An `if`'s value made in its then block with a `let` of the name an arm's `ref mut` binding has: the block's
// local, not the arm's binding (typed-arena's IterMut::next): `self.state` is not borrowed where it is assigned
use std::slice;

enum State<'a, T> {
    Rest { index: usize, inner: slice::IterMut<'a, T> },
    Current { iter: slice::IterMut<'a, T> },
}

struct Chunks<T> {
    rest: Vec<Vec<T>>,
    current: Vec<T>,
}

struct IterMut<'a, T> {
    chunks: &'a mut Chunks<T>,
    state: State<'a, T>,
}

impl<'a, T> Iterator for IterMut<'a, T> {
    type Item = &'a mut T;
    fn next(&mut self) -> Option<&'a mut T> {
        loop {
            self.state = match self.state {
                State::Rest { mut index, ref mut inner } => match inner.next() {
                    Some(item) => return Some(item),
                    None => {
                        index += 1;
                        if index < self.chunks.rest.len() {
                            let inner = self.chunks.rest[index].iter_mut();
                            let inner = unsafe { std::mem::transmute(inner) };
                            State::Rest { index, inner }
                        } else {
                            let iter = self.chunks.current.iter_mut();
                            let iter = unsafe { std::mem::transmute(iter) };
                            State::Current { iter }
                        }
                    }
                },
                State::Current { ref mut iter } => return iter.next(),
            };
        }
    }
}

fn main() {
    let mut chunks = Chunks { rest: vec![vec![1, 2], vec![3]], current: vec![4, 5] };
    let first: slice::IterMut<'_, i32> = unsafe { std::mem::transmute(chunks.rest[0].iter_mut()) };
    let it = IterMut { chunks: &mut chunks, state: State::Rest { index: 0, inner: first } };
    let mut total = 0;
    for x in it {
        *x *= 10;
        total += *x;
    }
    println!("{total} {:?} {:?}", chunks.rest, chunks.current);
}
