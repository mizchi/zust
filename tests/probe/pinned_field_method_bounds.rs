use std::pin::Pin;
trait Sink {
    fn flush(self: Pin<&mut Self>) -> u32;
}
trait Write {
    fn flush(self: Pin<&mut Self>) -> u32;
}
struct Both;
impl Sink for Both {
    fn flush(self: Pin<&mut Self>) -> u32 {
        10
    }
}
impl Write for Both {
    fn flush(self: Pin<&mut Self>) -> u32 {
        20
    }
}
struct Feed<'a, T>(&'a mut T);
impl<T: Unpin> Feed<'_, T> {
    fn pin(&mut self) -> Pin<&mut T> {
        Pin::new(self.0)
    }
}
struct Send<'a, T> {
    feed: Feed<'a, T>,
}
impl<T: Write + Unpin> Send<'_, T> {
    fn poll(mut self: Pin<&mut Self>) -> u32 {
        let this = &mut *self;
        this.feed.pin().flush()
    }
}
fn main() {
    let mut value = Both;
    let mut sender = Send {
        feed: Feed(&mut value),
    };
    println!("{}", Pin::new(&mut sender).poll());
}
