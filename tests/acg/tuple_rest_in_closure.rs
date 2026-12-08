// A tuple pattern with `..` takes the scrutinee's arity, also in a closure whose return type is inferred
// (tokio's `join!`: `let (_, fut, ..) = &mut *futures;`)
fn main() {
    let mut futures = (Some(1u8), Some(2u16), Some(3u32));
    let futures = &mut futures;
    let mut take = move || {
        let a = {
            let (fut, ..) = &mut *futures;
            fut.take()
        };
        let b = {
            let (_, fut, ..) = &mut *futures;
            fut.take()
        };
        let c = {
            let (.., fut) = &mut *futures;
            fut.take()
        };
        (a, b, c)
    };
    println!("{:?}", take());
    println!("{:?}", take());
}
