use std::{
    future::Future,
    pin::Pin,
    task::{Context, Poll},
};

trait TryValue {
    type Ok;
    type Error;
}

impl<F, T, E> TryValue for F
where
    F: Future<Output = Result<T, E>> + ?Sized,
{
    type Ok = T;
    type Error = E;
}

struct Wrapped<F>(F);

impl<F, T, E> Future for Wrapped<F>
where
    F: Future<Output = Result<T, E>> + Unpin,
{
    type Output = Result<T, E>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0).poll(cx)
    }
}

type Boxed = Pin<Box<dyn Future<Output = Result<u32, i16>> + Send>>;
type Value = <Wrapped<Boxed> as TryValue>::Ok;
type Error = <Wrapped<Boxed> as TryValue>::Error;

fn answer() -> Result<Value, Error> {
    Ok(12)
}

fn main() {
    assert_eq!(answer().unwrap(), 12);
}
