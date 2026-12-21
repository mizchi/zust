use std::pin::Pin;
trait Sink<Item> {
    type Error;
    fn stop(&mut self) -> u8;
}
impl<T, S: Sink<T> + ?Sized + Unpin> Sink<T> for Pin<Box<S>> {
    type Error = S::Error;
    fn stop(&mut self) -> u8 {
        self.as_mut().get_mut().stop()
    }
}
trait SinkExt<Item>: Sink<Item> {
    fn close(&mut self) -> u8 {
        self.stop()
    }
}
impl<T, S: Sink<T> + ?Sized> SinkExt<T> for S {}
struct Inner {
    sink: Option<Pin<Box<dyn Sink<u32, Error = ()> + Unpin>>>,
}
impl Inner {
    fn close(&mut self) -> u8 {
        self.sink.take().unwrap().close()
    }
}
struct Test;
impl Sink<u32> for Test {
    type Error = ();
    fn stop(&mut self) -> u8 {
        42
    }
}
fn main() {
    let mut s = Inner {
        sink: Some(Box::pin(Test)),
    };
    println!("{}", s.close());
}
