use std::mem::size_of;

trait Service<R> {
    type Error;
}

struct Request<T>(T);
struct Name;
struct Connector;
impl Service<Name> for Connector {
    type Error = u64;
}
impl Service<Request<u8>> for Connector {
    type Error = u16;
}

trait Policy<B, E> {}
struct Redirect;
impl<E> Policy<u8, E> for Redirect {}

fn error_size<P, B, E>(_: &P, _: &B) -> usize
where
    P: Policy<B, E>,
{
    size_of::<E>()
}

fn run<S, P, B>(_: S, policy: P, body: B) -> usize
where
    S: Service<Request<B>>,
    P: Policy<B, S::Error>,
{
    error_size(&policy, &body)
}

fn main() {
    assert_eq!(run(Connector, Redirect, 1u8), 2);
}
