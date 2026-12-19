use std::pin::Pin;

#[pin_project::pin_project]
struct Payload {
    #[pin]
    inner: u32,
    label: u32,
}

fn main() {
    let mut payload = Payload {
        inner: 40,
        label: 6,
    };
    let fields = Pin::new(&mut payload).project();
    *fields.inner.get_mut() += 2;
    *fields.label += 1;
    assert_eq!((payload.inner, payload.label), (42, 7));
}
