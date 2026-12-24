use std::future::{Future, Ready, ready};
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
type Error = Box<dyn std::error::Error + Send + Sync>;
type Result<T> = std::result::Result<T, Error>;
type Conn = Ready<Result<()>>;
struct Server {
    state: State,
}
enum State {
    H1 { conn: Conn },
    Done,
}
struct Project<'a> {
    state: Pin<&'a mut State>,
}
enum StateProject<'a> {
    H1 { conn: Pin<&'a mut Conn> },
    Done,
}
impl Server {
    fn project(self: Pin<&mut Self>) -> Project<'_> {
        Project {
            state: Pin::new(&mut self.get_mut().state),
        }
    }
}
impl State {
    fn project(self: Pin<&mut Self>) -> StateProject<'_> {
        match self.get_mut() {
            Self::H1 { conn } => StateProject::H1 {
                conn: Pin::new(conn),
            },
            Self::Done => StateProject::Done,
        }
    }
}
impl Future for Server {
    type Output = Result<()>;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        loop {
            let mut this = self.as_mut().project();
            match this.state.as_mut().project() {
                StateProject::H1 { conn } => return conn.poll(cx).map_err(Into::into),
                StateProject::Done => return Poll::Ready(Ok(())),
            }
        }
    }
}
fn main() {
    let mut server = Server {
        state: State::H1 {
            conn: ready(Ok(())),
        },
    };
    let mut cx = Context::from_waker(Waker::noop());
    println!("{}", Pin::new(&mut server).poll(&mut cx).is_ready());
    server.state = State::Done;
    assert!(Pin::new(&mut server).poll(&mut cx).is_ready());
}
