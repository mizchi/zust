use std::borrow::{Borrow, BorrowMut};
use std::pin::Pin;

struct ReadState(u8);
struct WriteState(u8);
struct Frames {
    read: ReadState,
    write: WriteState,
}

impl Borrow<ReadState> for Frames {
    fn borrow(&self) -> &ReadState {
        &self.read
    }
}

impl BorrowMut<ReadState> for Frames {
    fn borrow_mut(&mut self) -> &mut ReadState {
        &mut self.read
    }
}

impl Borrow<WriteState> for Frames {
    fn borrow(&self) -> &WriteState {
        &self.write
    }
}

impl BorrowMut<WriteState> for Frames {
    fn borrow_mut(&mut self) -> &mut WriteState {
        &mut self.write
    }
}

trait Flush {
    fn flush(self: Pin<&mut Self>) -> u8;
}

struct Inner<S> {
    state: S,
}

impl<S: BorrowMut<WriteState> + Unpin> Flush for Inner<S> {
    fn flush(self: Pin<&mut Self>) -> u8 {
        let inner = self.get_mut();
        let before = inner.state.borrow().0;
        let WriteState(value) = inner.state.borrow_mut();
        *value = before + 1;
        *value
    }
}

struct Outer(Inner<Frames>);

impl Flush for Outer {
    fn flush(self: Pin<&mut Self>) -> u8 {
        Pin::new(&mut self.get_mut().0).flush()
    }
}

fn main() {
    let mut io = Outer(Inner { state: Frames { read: ReadState(9), write: WriteState(3) } });
    println!("{}", Pin::new(&mut io).flush());
    assert_eq!(io.0.state.read.0, 9);
    assert_eq!(io.0.state.write.0, 4);
}
