use std::{pin::Pin, task::Poll};

trait Step {
    type Output;
    fn step(self: Pin<&mut Self>) -> Poll<Self::Output>;

    fn wait(mut self) -> Self::Output
    where
        Self: Sized + Unpin,
    {
        let mut this = Pin::new(&mut self);
        loop {
            if let Poll::Ready(result) = this.as_mut().step() {
                return result;
            }
        }
    }
}

struct Inner<'a, T> {
    value: &'a T,
    pending: bool,
}

impl<'a, T> Step for Inner<'a, T> {
    type Output = &'a T;

    fn step(self: Pin<&mut Self>) -> Poll<Self::Output> {
        let this = self.get_mut();
        if this.pending {
            this.pending = false;
            Poll::Pending
        } else {
            Poll::Ready(this.value)
        }
    }
}

struct Outer<'a> {
    inner: Inner<'a, u32>,
}

fn projected<'a>(outer: Pin<&mut Outer<'a>>) -> Poll<&'a u32> {
    let mut inner = Pin::new(&mut outer.get_mut().inner);
    let Poll::Ready(result) = inner.as_mut().step() else {
        return Poll::Pending;
    };
    inner.as_mut().get_mut().pending = true;
    Poll::Ready(result)
}

fn main() {
    let value = 5;
    println!("{}", Inner { value: &value, pending: true }.wait());
    let mut outer = Outer { inner: Inner { value: &value, pending: false } };
    println!("{:?}", projected(Pin::new(&mut outer)));
}
