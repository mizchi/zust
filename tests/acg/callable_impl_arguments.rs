use std::future::Future;

trait Reply {}
impl Reply for u8 {}

trait Dispatch<Args, State> {
    fn tag(&self) -> u8;
}

impl<F, Fut, Res, S> Dispatch<(), S> for F
where
    F: FnOnce() -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Res> + Send,
    Res: Reply,
{
    fn tag(&self) -> u8 { 11 }
}

trait Extract<S, M> {}
impl Extract<(), bool> for u8 {}

impl<F, Fut, Res, S, M, A> Dispatch<(M, A), S> for F
where
    F: FnOnce(A) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Res> + Send,
    Res: Reply,
    A: Extract<S, M> + Send,
{
    fn tag(&self) -> u8 { 22 }
}

fn dispatch<H, A, S>(handler: H, _: S) -> u8
where
    H: Dispatch<A, S>,
{
    handler.tag()
}

async fn zero() -> u8 { 7 }
async fn one(x: u8) -> u8 { x + 1 }

fn main() {
    assert_eq!(dispatch(zero, ()), 11);
    assert_eq!(dispatch(one, ()), 22);
    println!("11 22");
}
