use std::future::Future;
use std::pin::{Pin, pin};
use std::task::{Context, Poll, Waker};

trait Service {
    type Response: Future<Output = u32>;
    fn request(&mut self, input: u32) -> Self::Response;
}

struct Counter(u32);
impl Service for Counter {
    type Response = Pin<Box<dyn Future<Output = u32> + Send>>;
    fn request(&mut self, input: u32) -> Self::Response {
        self.0 += input;
        let value = self.0;
        Box::pin(async move { value })
    }
}

struct Container<S> {
    rest: u32,
    svc: S,
}
struct ContainerProj<'a, S> {
    rest: &'a mut u32,
    svc: &'a mut S,
}
impl<S> Container<S> {
    fn project<'p>(self: Pin<&'p mut Self>) -> ContainerProj<'p, S> {
        let this = unsafe { self.get_unchecked_mut() };
        ContainerProj {
            rest: &mut this.rest,
            svc: &mut this.svc,
        }
    }
}
enum State<F> {
    Running { fut: F },
    Idle,
}
enum StateProj<'a, F> {
    Running { fut: Pin<&'a mut F> },
    Idle,
}
impl<F> State<F> {
    fn project(self: Pin<&mut Self>) -> StateProj<'_, F> {
        match unsafe { self.get_unchecked_mut() } {
            Self::Running { fut } => StateProj::Running {
                fut: unsafe { Pin::new_unchecked(fut) },
            },
            Self::Idle => StateProj::Idle,
        }
    }
}
struct Retry<S: Service> {
    outer: Container<S>,
    state: State<S::Response>,
}
struct RetryProj<'a, S: Service + 'a> {
    outer: Pin<&'a mut Container<S>>,
    state: Pin<&'a mut State<S::Response>>,
}
impl<S: Service> Retry<S> {
    fn project(self: Pin<&mut Self>) -> RetryProj<'_, S> {
        let this = unsafe { self.get_unchecked_mut() };
        RetryProj {
            outer: unsafe { Pin::new_unchecked(&mut this.outer) },
            state: unsafe { Pin::new_unchecked(&mut this.state) },
        }
    }
}
impl<S: Service> Future for Retry<S> {
    type Output = u32;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut this = self.project();
        loop {
            match this.state.as_mut().project() {
                StateProj::Running { fut } => {
                    let result = std::task::ready!(fut.poll(cx));
                    if this.outer.rest == 0 {
                        return Poll::Ready(result);
                    }
                    this.state.set(State::Idle);
                }
                StateProj::Idle => {
                    let project = this.outer.as_mut().project();
                    *project.rest -= 1;
                    this.state.set(State::Running {
                        fut: this.outer.as_mut().project().svc.request(3),
                    });
                }
            }
        }
    }
}
fn main() {
    let mut x = pin!(Retry {
        outer: Container {
            rest: 2,
            svc: Counter(1)
        },
        state: State::Idle
    });
    let mut cx = Context::from_waker(Waker::noop());
    assert_eq!(x.as_mut().poll(&mut cx), Poll::Ready(7));
}
