use std::borrow::Borrow;
use std::pin::Pin;
use std::sync::Arc;

struct Listener<B> {
    event: B,
}

impl<B: Borrow<u32>> Listener<B> {
    fn wait_internal(self: Pin<&mut Self>) -> u32 {
        *self.event.borrow()
    }
}

fn wait_generic<B: Borrow<u32>>(listener: Pin<&mut Listener<B>>) -> u32 {
    listener.wait_internal()
}

fn main() {
    let mut a = Box::pin(Listener { event: 7u32 });
    let mut b = Box::pin(Listener { event: Arc::new(8u32) });
    let number = 9u32;
    let mut c = Box::pin(Listener { event: &number });
    println!("{} {} {}", a.as_mut().wait_internal(), b.as_mut().wait_internal(), wait_generic(c.as_mut()));

    let payload = Payload(7u8);
    let mut d = Box::pin(WithPayload(&payload, std::marker::PhantomData::<u8>));
    println!("{}", d.as_mut().wait(()));
}

struct Payload<T>(T);
struct WithPayload<T, B>(B, std::marker::PhantomData<T>);

trait Wait {
    fn wait<S>(self: Pin<&mut Self>, state: S) -> u32;
}

impl<T, B: Borrow<Payload<T>>> Wait for WithPayload<T, B> {
    fn wait<S>(self: Pin<&mut Self>, _state: S) -> u32 {
        let _ = Borrow::<Payload<T>>::borrow(&self.0);
        10
    }
}
