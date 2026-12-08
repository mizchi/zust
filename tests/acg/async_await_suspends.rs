// Two async bodies polled in turn by a hand-written executor: each `.await` of a future that is pending once
// suspends its body, so the bodies interleave
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

struct YieldOnce(bool);
impl Future for YieldOnce {
    type Output = ();
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.0 {
            Poll::Ready(())
        } else {
            self.0 = true;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }
}

async fn step(name: &str, i: u32) -> u32 {
    println!("{name} before {i}");
    YieldOnce(false).await;
    println!("{name} after {i}");
    i * 10
}

async fn worker(name: &'static str, n: u32) -> u32 {
    let mut sum = 0;
    for i in 0..n {
        sum += step(name, i).await;
    }
    sum
}

fn main() {
    let mut tasks: Vec<Pin<Box<dyn Future<Output = u32>>>> = vec![Box::pin(worker("a", 3)), Box::pin(worker("b", 2))];
    let mut done: Vec<Option<u32>> = vec![None; tasks.len()];
    let mut cx = Context::from_waker(Waker::noop());
    let mut round = 0;
    while done.iter().any(|d| d.is_none()) {
        for (k, t) in tasks.iter_mut().enumerate() {
            if done[k].is_none() {
                if let Poll::Ready(v) = t.as_mut().poll(&mut cx) {
                    println!("task {k} ready {v} in round {round}");
                    done[k] = Some(v);
                }
            }
        }
        round += 1;
    }
    // (a future dropped while it waits: the next one still runs)
    let mut left = Box::pin(worker("c", 5));
    let _ = left.as_mut().poll(&mut cx);
    drop(left);
    let mut last = Box::pin(worker("d", 1));
    while last.as_mut().poll(&mut cx).is_pending() {}
    println!("done {:?}", done);
}
