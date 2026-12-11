#[derive(Default)]
struct GenericRequest<T>(T);

impl<T> GenericRequest<T> {
    fn new(body: T) -> Self {
        Self(body)
    }

    fn into_parts(self) -> (u16, T) {
        (200, self.0)
    }
}

type Request<T = String> = GenericRequest<T>;
type Fixed = GenericRequest<u8>;

fn main() {
    let request = Request::new(());
    let (status, ()) = request.into_parts();
    assert_eq!(status, 200);

    let constructor: fn(u32) -> GenericRequest<u32> = Request::new;
    assert_eq!(constructor(42).0, 42);

    let default: GenericRequest<u16> = Request::default();
    assert_eq!(default.0, 0);

    let written = Request::<u16>::new(7);
    assert_eq!(written.0, 7u16);

    let fixed = Fixed::new(9);
    assert_eq!(fixed.0, 9u8);
}
