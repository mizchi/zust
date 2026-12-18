use std::pin::Pin;

trait Role {
    type Stream;
}

trait Wake {
    fn set_waker(&self, value: u32) -> u32;
}

struct Io;

impl Io {
    fn set_waker(&self, left: u32, right: u32) -> u32 {
        left + right
    }
}

impl Wake for Io {
    fn set_waker(&self, value: u32) -> u32 {
        self.set_waker(value, 10)
    }
}

struct Client;

impl Role for Client {
    type Stream = Io;
}

struct Machine<S>(S);

impl<S> Machine<S> {
    fn stream(&mut self) -> &mut S {
        &mut self.0
    }
}

struct Waiting<R: Role>(Machine<R::Stream>);

impl<R: Role> Waiting<R> {
    fn machine(&mut self) -> &mut Machine<R::Stream> {
        &mut self.0
    }
}

struct Handshake<R: Role>(Option<Waiting<R>>);

impl<R: Role> Handshake<R>
where
    R::Stream: Wake + Unpin,
{
    fn poll(mut self: Pin<&mut Self>) -> u32 {
        let mut waiting = self.as_mut().0.take().expect("future polled after completion");
        let machine = waiting.machine();
        machine.stream().set_waker(7)
    }
}

fn main() {
    let mut handshake = Handshake::<Client>(Some(Waiting(Machine(Io))));
    println!("{}", Pin::new(&mut handshake).poll());
    println!("{}", Io.set_waker(2, 3));
}
