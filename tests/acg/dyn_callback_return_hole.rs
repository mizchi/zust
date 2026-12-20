use std::task::Poll;
enum Either<A, B> {
    _0(A),
    _1(B),
}
fn main() {
    let poller = |cx: &mut u8| {
        let mut f = |_: &mut u8| Some(Poll::Ready(3u8).map(Either::_0));
        let f: &mut dyn FnMut(&mut u8) -> Option<Poll<_>> = &mut f;
        let mut g = |_: &mut u8| Some(Poll::Ready(4i32).map(Either::_1));
        let g: &mut dyn FnMut(&mut u8) -> Option<Poll<_>> = &mut g;
        let mut a = [f, g];
        for p in &mut a {
            let p: &mut &mut dyn FnMut(&mut u8) -> Option<Poll<_>> = p;
            match p(cx) {
                Some(x @ Poll::Ready(_)) => return x,
                _ => {}
            }
        }
        Poll::Pending
    };
    match poller(&mut 0) {
        Poll::Ready(Either::_0(x)) => println!("{}", x),
        _ => {}
    }
}
