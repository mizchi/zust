use std::pin::Pin;
use std::sync::Arc;

mod trait_exports {
    pub use std::borrow::Borrow as r#standard;
}
use trait_exports::r#standard as Borrow;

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

    assert_eq!(*std::borrow::Borrow::<u32>::borrow(&11u32), 11);
    assert_eq!(*::core::borrow::Borrow::<u32>::borrow(&12u32), 12);
    assert_eq!(*local::Borrow::<u32>::borrow(&7u32), 99);
}

mod local {
    pub struct Borrow<T>(T);

    impl<T> Borrow<T> {
        pub fn borrow(_: &u32) -> &'static u32 {
            &99
        }
    }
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
