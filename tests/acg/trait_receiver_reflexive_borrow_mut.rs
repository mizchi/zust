use std::{borrow::BorrowMut, pin::Pin};

struct State(u32);
struct Reader<S>(S);

trait Read {
    fn read(self: Pin<&mut Self>) -> u32;
}

impl<S: BorrowMut<State>> Read for Reader<S> {
    fn read(self: Pin<&mut Self>) -> u32 {
        let state: &mut State = unsafe { self.get_unchecked_mut() }.0.borrow_mut();
        state.0 += 1;
        state.0
    }
}

fn main() {
    let mut reader = Box::pin(Reader(State(41)));
    assert_eq!(reader.as_mut().read(), 42);
}
