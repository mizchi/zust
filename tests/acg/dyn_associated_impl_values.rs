use std::future::Future;
use std::pin::Pin;

trait Service<Request> {
    type Response;
    type Future;

    fn call(request: Request) -> Self::Future;
}

struct Next;

fn ready_u16(value: u16) -> Pin<Box<dyn Future<Output = Option<u16>> + Send>> {
    Box::pin(std::future::ready(Some(value)))
}

fn ready_u32(value: u32) -> Pin<Box<dyn Future<Output = Option<u32>> + Send>> {
    Box::pin(std::future::ready(Some(value)))
}

impl Service<u8> for Next {
    type Future = Pin<Box<dyn Future<Output = Option<Self::Response>> + Send>>;
    type Response = u16;

    fn call(request: u8) -> Self::Future {
        ready_u16(u16::from(request))
    }
}

impl Service<u16> for Next {
    type Response = u32;
    type Future = Pin<Box<dyn Future<Output = Option<Self::Response>> + Send>>;

    fn call(request: u16) -> Self::Future {
        ready_u32(u32::from(request))
    }
}

fn main() {
    let _: Pin<Box<dyn Future<Output = Option<u16>> + Send>> = <Next as Service<u8>>::call(7);
    let _: Pin<Box<dyn Future<Output = Option<u32>> + Send>> = <Next as Service<u16>>::call(11);
}
