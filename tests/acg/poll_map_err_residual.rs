use std::task::Poll;

fn validate() -> Result<(), u16> {
    Err(7)
}

fn process<T>(_: T) -> Poll<Result<u32, (u16, Option<T>)>> {
    validate().map_err(|error| (error, None))?;
    Poll::Ready(Ok(42))
}

fn process_next<T>(_: T) -> Poll<Option<Result<u32, (u16, Option<T>)>>> {
    validate().map_err(|error| (error, None))?;
    Poll::Ready(Some(Ok(42)))
}

fn main() {
    assert_eq!(process(1u8), Poll::Ready(Err((7, None))));
    assert_eq!(process_next(1u8), Poll::Ready(Some(Err((7, None)))));
}
