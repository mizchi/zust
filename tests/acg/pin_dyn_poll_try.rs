use std::io::{self, Error, ErrorKind};
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

trait Poller {
    fn poll_status(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<u32>>;
}

struct Driver(u32);

impl Poller for Driver {
    fn poll_status(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<u32>> {
        let previous = self.as_mut().get_mut().0;
        self.as_mut().get_mut().0 += 1;
        match previous {
            0 => Poll::Pending,
            1 => Poll::Ready(Ok(42)),
            _ => Poll::Ready(Err(Error::new(ErrorKind::WouldBlock, "wait"))),
        }
    }
}

struct Connection {
    driver: Pin<Box<dyn Poller>>,
}

impl Connection {
    fn progress(&mut self, cx: &mut Context<'_>) -> io::Result<Poll<u32>> {
        let state = self.driver.as_mut().poll_status(cx)?;
        Ok(state)
    }
}

fn main() {
    let mut connection = Connection { driver: Box::pin(Driver(0)) };
    let mut cx = Context::from_waker(Waker::noop());
    assert_eq!(connection.progress(&mut cx).unwrap(), Poll::Pending);
    assert_eq!(connection.progress(&mut cx).unwrap(), Poll::Ready(42));
    assert_eq!(connection.progress(&mut cx).unwrap_err().kind(), ErrorKind::WouldBlock);
}
