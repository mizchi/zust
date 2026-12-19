use std::task::Poll;

struct Context<'a>(&'a str);

fn with<R>(f: impl FnOnce(&()) -> R) -> R {
    f(&())
}

fn poll_once<T, F: FnMut(&mut Context) -> Poll<T>>(mut f: F) -> T {
    let name = String::from("context");
    let mut cx = Context(&name);
    loop {
        if let Poll::Ready(value) = f(&mut cx) {
            return value;
        }
    }
}

fn with_context<T, F: FnMut(&mut Context<'_>) -> Poll<T>>(mut f: F) -> T {
    with(|_| {
        let name = String::from("context");
        let mut cx = Context(&name);
        loop {
            if let Poll::Ready(value) = f(&mut cx) {
                return value;
            }
        }
    })
}

fn main() {
    let result = String::from("result");
    println!("{}", poll_once(|_| Poll::Ready(result.as_str())));
    let value = with_context(|cx| {
        assert_eq!(cx.0, "context");
        Poll::Ready(result.as_str())
    });
    println!("{value}");
}
