use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};

struct Gate { open: Arc<Mutex<bool>>, waker: Arc<Mutex<Option<Waker>>> }
impl Future for Gate {
    type Output = u32;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<u32> {
        if *self.open.lock().unwrap() { Poll::Ready(7) } else {
            *self.waker.lock().unwrap() = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}
struct Flag(Mutex<bool>);
impl Wake for Flag { fn wake(self: Arc<Self>) { *self.0.lock().unwrap() = true; } }

async fn inner(g: Gate) -> u32 { println!("inner start"); let v = g.await; println!("inner got {v}"); v + 1 }
async fn outer(g: Gate) -> u32 { println!("outer start"); let v = inner(g).await; v * 2 }

fn main() {
    let open = Arc::new(Mutex::new(false));
    let wk = Arc::new(Mutex::new(None));
    let mut fut = Box::pin(outer(Gate { open: open.clone(), waker: wk.clone() }));
    let flag = Arc::new(Flag(Mutex::new(false)));
    let waker = Waker::from(flag.clone());
    let mut cx = Context::from_waker(&waker);
    for i in 0..3 {
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(v) => { println!("ready {v} at {i}"); break; }
            Poll::Pending => {
                println!("pending at {i}, waker stored: {}", wk.lock().unwrap().is_some());
                if i == 1 { *open.lock().unwrap() = true; wk.lock().unwrap().take().unwrap().wake(); println!("woken: {}", *flag.0.lock().unwrap()); }
            }
        }
    }
}
