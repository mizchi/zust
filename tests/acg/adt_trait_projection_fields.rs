trait Service<R> {
    type Future;
    fn call(&mut self, request: R) -> Self::Future;
}

struct Base;

impl Service<u16> for Base {
    type Future = u32;
    fn call(&mut self, request: u16) -> Self::Future {
        request as u32
    }
}

impl Service<u8> for Base {
    type Future = i64;
    fn call(&mut self, request: u8) -> Self::Future {
        i64::from(request) + 1
    }
}

struct State<S, R>(S::Future)
where
    S: Service<R>;

enum Stored<S, R>
where
    S: Service<R>,
{
    State(State<S, R>),
    Direct(S::Future),
}

fn record<S: Service<R>, R>(service: &mut S, request: R) -> State<S, R> {
    State(service.call(request))
}

fn main() {
    let stored: Stored<Base, u8> = Stored::State(record(&mut Base, 9u8));
    let Stored::State(result) = stored else {
        panic!()
    };
    let value: i64 = result.0;
    assert_eq!(value, 10);
    let Stored::<Base, u16>::Direct(value) = Stored::Direct(19u32) else {
        panic!()
    };
    assert_eq!(value, 19);
}
