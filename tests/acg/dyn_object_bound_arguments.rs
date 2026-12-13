trait Service<Request> {
    type Response;
    fn ready(&mut self) -> Self::Response;
}

impl<S: Service<Request> + ?Sized, Request> Service<Request> for Box<S> {
    type Response = S::Response;

    fn ready(&mut self) -> Self::Response {
        println!("box");
        (**self).ready()
    }
}

trait Direct<Request>: Service<Request> {}
trait Rebound<Request>: Service<Option<Request>> {}

struct Response;

impl Service<u8> for Response {
    type Response = u16;

    fn ready(&mut self) -> u16 {
        42
    }
}

impl Service<Option<u8>> for Response {
    type Response = u32;

    fn ready(&mut self) -> u32 {
        84
    }
}

impl Direct<u8> for Response {}
impl Rebound<u8> for Response {}

fn direct(service: &mut Box<dyn Direct<u8, Response = u16>>) -> u16 {
    service.ready()
}

fn rebound(service: &mut Box<dyn Rebound<u8, Response = u32>>) -> u32 {
    service.ready()
}

fn main() {
    let mut first: Box<dyn Direct<u8, Response = u16>> = Box::new(Response);
    let mut second: Box<dyn Rebound<u8, Response = u32>> = Box::new(Response);
    assert_eq!(direct(&mut first), 42);
    assert_eq!(rebound(&mut second), 84);
}
