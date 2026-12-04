// Poll::map / map_ok / map_err, Poll's derives (Debug, PartialEq, Ord, Hash), and `poll_fn` by its bare name
use std::collections::HashSet;
use std::future::poll_fn;
use std::io;
use std::pin::Pin;
use std::future::Future;
use std::task::{Context, Poll, Waker};

fn len(p: Poll<String>) -> Poll<usize> {
    p.map(|s| s.len())
}
fn doubled(p: Poll<io::Result<u32>>) -> Poll<Result<u64, String>> {
    p.map_ok(|n| n as u64 * 2).map_err(|e| e.to_string())
}
fn item(p: Poll<Option<Result<u8, u8>>>) -> Poll<Option<Result<char, String>>> {
    p.map_ok(|b| b as char).map_err(|e| format!("e{e}"))
}
fn main() {
    println!("{:?} {:?}", len(Poll::Ready("abc".to_string())), len(Poll::Pending));
    println!("{:?}", doubled(Poll::Ready(Ok(21))));
    println!("{:?}", doubled(Poll::Ready(Err(io::Error::new(io::ErrorKind::Other, "boom")))));
    println!("{:?}", doubled(Poll::Pending));
    println!("{:?} {:?} {:?} {:?}", item(Poll::Ready(Some(Ok(b'x')))), item(Poll::Ready(Some(Err(7)))), item(Poll::Ready(None)), item(Poll::Pending));
    // (the derives)
    let a: Poll<u8> = Poll::Ready(1);
    let b = a;
    println!("{} {} {}", a == b, a < Poll::Pending, a.clone() != Poll::Ready(2));
    let mut set = HashSet::new();
    set.insert(a);
    set.insert(Poll::Pending);
    set.insert(b);
    println!("{}", set.len());
    let p: Poll<&str> = Poll::Ready("text");
    println!("{p:?} {:#?}", Poll::<()>::Pending);
    // (poll_fn by its bare name)
    let mut n = 0;
    let mut f = poll_fn(|_cx| {
        n += 1;
        if n < 3 { Poll::Pending } else { Poll::Ready(n * 10) }
    });
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        match Pin::new(&mut f).poll(&mut cx) {
            Poll::Ready(v) => {
                println!("ready {v}");
                break;
            }
            Poll::Pending => println!("pending"),
        }
    }
}
