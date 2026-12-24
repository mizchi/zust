use std::future::{Future, Ready};
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
type BoxError = Box<dyn std::error::Error + Send + Sync>;
pub struct H { st: Option<Ready<Result<u32, BoxError>>>, error: Option<BoxError> }
impl H {
    fn run(&mut self, cx: &mut Context<'_>) -> u32 {
        let mut state;
        loop {
            match self.st {
                Some(ref mut f) => match Pin::new(f).poll(cx) {
                    Poll::Ready(Ok(n)) => return n,
                    Poll::Ready(Err(e)) => { state = None; self.error = Some(e); break; }
                    Poll::Pending => return 0,
                },
                None => return 0,
            }
        }
        self.st = state;
        7
    }
}
fn main() {
    let mut cx = Context::from_waker(Waker::noop());
    let mut h = H { st: Some(std::future::ready(Err("bad".into()))), error: None };
    println!("{} {}", h.run(&mut cx), h.error.unwrap());
}
