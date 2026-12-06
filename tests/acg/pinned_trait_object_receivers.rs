use std::pin::Pin;

trait Step {
    type Output;

    fn step(self: Pin<&mut Self>, delta: u32) -> Self::Output;
    fn current(self: Pin<&Self>) -> Self::Output;
}

struct Counter(u32);

impl Step for Counter {
    type Output = u32;

    fn step(mut self: Pin<&mut Self>, delta: u32) -> Self::Output {
        self.as_mut().get_mut().0 += delta;
        self.get_mut().0
    }

    fn current(self: Pin<&Self>) -> Self::Output {
        self.get_ref().0
    }
}

struct Holder<T> {
    inner: Pin<Box<dyn Step<Output = T> + Send>>,
}

impl<T> Holder<T> {
    fn more(mut self: Pin<&mut Self>, delta: u32) -> T {
        self.inner.as_mut().step(delta)
    }
}

fn main() {
    let mut concrete = Counter(10);
    let erased: &mut dyn Step<Output = u32> = &mut concrete;
    let mut pinned = unsafe { Pin::new_unchecked(erased) };
    let first = pinned.as_mut().step(3);
    let second = pinned.as_mut().step(7);
    let shared = pinned.as_ref().current();
    println!("{first} {second} {shared}");

    let mut holder: Holder<u32> = Holder { inner: Box::pin(Counter(30)) };
    let mut holder = Pin::new(&mut holder);
    println!("{} {}", holder.as_mut().more(2), holder.as_mut().more(3));
}
