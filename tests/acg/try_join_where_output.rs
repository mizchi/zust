use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
struct TryJoin2<F1, F2> { a: F1, b: F2 }
impl<F1, F2, T1, T2, E> Future for TryJoin2<F1, F2> where F1: Future<Output = Result<T1, E>> + Unpin, F2: Future<Output = Result<T2, E>> + Unpin {
    type Output = Result<(T1, T2), E>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let me = self.get_mut();
        let x = match Pin::new(&mut me.a).poll(cx) { Poll::Ready(Ok(x)) => x, Poll::Ready(Err(e)) => return Poll::Ready(Err(e)), Poll::Pending => return Poll::Pending };
        let y = match Pin::new(&mut me.b).poll(cx) { Poll::Ready(Ok(x)) => x, Poll::Ready(Err(e)) => return Poll::Ready(Err(e)), Poll::Pending => return Poll::Pending };
        Poll::Ready(Ok((x, y)))
    }
}
fn try_join2<F1, F2>(a: F1, b: F2) -> TryJoin2<F1, F2> { TryJoin2 { a, b } }
async fn run() -> Result<u32, String> {
    let (x, y) = try_join2(std::future::ready(Ok::<u8, String>(1)), std::future::ready(Ok::<u16, String>(2))).await?;
    Ok(x as u32 + y as u32)
}
fn main() {
    let w = std::task::Waker::noop();
    let mut cx = Context::from_waker(&w);
    let mut f = Box::pin(run());
    println!("{:?}", f.as_mut().poll(&mut cx));
}
