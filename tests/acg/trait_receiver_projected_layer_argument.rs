trait Layer<S> {
    type Service;
    fn layer(&self, service: S) -> Self::Service;
}

struct Stack<Inner, Outer>(Inner, Outer);

impl<S, Inner, Outer> Layer<S> for Stack<Inner, Outer>
where
    Inner: Layer<S>,
    Outer: Layer<Inner::Service>,
{
    type Service = Outer::Service;
    fn layer(&self, service: S) -> Self::Service {
        let inner = self.0.layer(service);
        self.1.layer(inner)
    }
}

struct Identity;
impl<S> Layer<S> for Identity {
    type Service = S;
    fn layer(&self, service: S) -> S {
        service
    }
}

struct Map<F>(F);
struct Mapped<S, F>(S, F);

impl<S, F: Clone> Layer<S> for Map<F> {
    type Service = Mapped<S, F>;
    fn layer(&self, service: S) -> Self::Service {
        Mapped(service, self.0.clone())
    }
}

fn main() {
    let stack = Stack(Map(|value: &str| value.len()), Identity);
    let Mapped(prefix, map) = stack.layer(39usize);
    assert_eq!(prefix + map("foo"), 42);
}
