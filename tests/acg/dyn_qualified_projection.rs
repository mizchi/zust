trait Service<Request> {
    type Response;
    fn call(&mut self, request: Request) -> Self::Response;
}

trait CloneService<Request>: Service<Request> {}

trait Mid<Request>: CloneService<Request> {}
trait Outer<Request>: Mid<Option<Request>> {}

type Plain = dyn Service<u8, Response = u16>;

fn direct(object: &mut Plain) -> <Plain as Service<u8>>::Response {
    object.call(2u8)
}

fn through_two_supertraits(_: &dyn Outer<u8, Response = u16>) -> <dyn Outer<u8, Response = u16> as Service<Option<u8>>>::Response {
    23
}

struct Twice;

impl Service<u8> for Twice {
    type Response = u16;
    fn call(&mut self, request: u8) -> Self::Response { u16::from(request) * 2 }
}

impl CloneService<u8> for Twice {}

fn call(object: &mut dyn CloneService<u8, Response = u16>) -> <dyn CloneService<u8, Response = u16> as Service<u8>>::Response {
    object.call(21u8)
}

fn main() {
    assert_eq!(call(&mut Twice), 42);
    assert_eq!(direct(&mut Twice), 4);
}
