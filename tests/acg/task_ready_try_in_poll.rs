// std::task::ready!, and `?` of a Result in a fn that returns `Poll<Result<..>>` / `Poll<Option<Result<..>>>`
use std::future::Future;
use std::pin::Pin;
use std::task::{ready, Context, Poll, Waker};

struct Count(u32);
impl Future for Count {
    type Output = u32;
    fn poll(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<u32> {
        self.0 += 1;
        if self.0 < 3 { Poll::Pending } else { Poll::Ready(self.0) }
    }
}
fn step(c: &mut Count, cx: &mut Context<'_>) -> Poll<String> {
    let v = ready!(Pin::new(c).poll(cx));
    Poll::Ready(format!("done {v}"))
}
// (a result inside: `?` after ready!, a trailing comma, the path form, and a nested use)
fn io(c: &mut Count, cx: &mut Context<'_>) -> Poll<Result<u32, String>> {
    let n = std::task::ready!(Pin::new(&mut *c).poll(cx));
    let r: Result<u32, String> = if n > 3 { Err(format!("too many: {n}")) } else { Ok(n) };
    Poll::Ready(Ok(r? + 1))
}
struct Twice(Count, Vec<String>);
impl Future for Twice {
    type Output = Vec<String>;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Vec<String>> {
        let me = &mut *self;
        let s = ready!(step(&mut me.0, cx));
        me.1.push(s);
        Poll::Ready(std::mem::take(&mut me.1))
    }
}
fn main() {
    let mut cx = Context::from_waker(Waker::noop());
    let mut c = Count(0);
    for _ in 0..3 {
        match step(&mut c, &mut cx) {
            Poll::Ready(s) => println!("{s}"),
            Poll::Pending => println!("pending"),
        }
    }
    let mut c = Count(0);
    for _ in 0..4 {
        match io(&mut c, &mut cx) {
            Poll::Ready(r) => println!("{r:?}"),
            Poll::Pending => println!("pending"),
        }
    }
    let mut t = Twice(Count(1), vec!["first".to_string()]);
    println!("{}", Pin::new(&mut t).poll(&mut cx).is_pending());
    more();
    discarded_ready();
    if let Poll::Ready(v) = Pin::new(&mut t).poll(&mut cx) {
        println!("{v:?}");
    }
}
// (a stream's shape: `Poll<Option<Result<T, E>>>`, the error converted by From)
#[derive(Debug)]
struct MyErr(String);
impl From<std::num::ParseIntError> for MyErr {
    fn from(e: std::num::ParseIntError) -> MyErr {
        MyErr(e.to_string())
    }
}
fn next(items: &mut Vec<&str>) -> Poll<Option<Result<i32, MyErr>>> {
    let Some(s) = items.pop() else { return Poll::Ready(None) };
    if s.is_empty() {
        return Poll::Pending;
    }
    let n: i32 = s.parse()?;
    Poll::Ready(Some(Ok(n * 2)))
}
fn unit(ok: bool) -> Poll<Result<(), ()>> {
    let r: Result<(), ()> = if ok { Ok(()) } else { Err(()) };
    r?;
    Poll::Ready(Ok(()))
}
#[test]
fn t() {}
pub fn more() {
    let mut items = vec!["x", "", "21"];
    for _ in 0..4 {
        println!("{:?}", next(&mut items));
    }
    println!("{:?} {:?}", unit(true), unit(false));
}

trait AsyncRead {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, count: &mut usize) -> Poll<std::io::Result<()>>;
}

struct Reader(u32);

impl AsyncRead for Reader {
    fn poll_read(mut self: Pin<&mut Self>, _: &mut Context<'_>, count: &mut usize) -> Poll<std::io::Result<()>> {
        self.0 += 1;
        match self.0 {
            1 => Poll::Pending,
            2 => {
                *count = 3;
                Poll::Ready(Ok(()))
            }
            _ => Poll::Ready(Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof))),
        }
    }
}

fn read<T: AsyncRead + ?Sized>(reader: Pin<&mut T>, cx: &mut Context<'_>) -> Poll<std::io::Result<usize>> {
    let count = {
        let mut count = 0;
        ready!(reader.poll_read(cx, &mut count)?);
        count
    };
    Poll::Ready(Ok(count))
}

fn discarded_ready() {
    let mut reader = Reader(0);
    let mut cx = Context::from_waker(Waker::noop());
    assert!(matches!(read(Pin::new(&mut reader), &mut cx), Poll::Pending));
    assert!(matches!(read(Pin::new(&mut reader), &mut cx), Poll::Ready(Ok(3))));
    assert!(matches!(read(Pin::new(&mut reader), &mut cx), Poll::Ready(Err(_))));
}
