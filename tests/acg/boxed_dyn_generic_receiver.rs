trait Service<Request> {
    type Response;
    fn call(&mut self, request: Request) -> Self::Response;
}

impl<S: Service<Request> + ?Sized, Request> Service<Request> for Box<S> {
    type Response = S::Response;

    fn call(&mut self, request: Request) -> Self::Response {
        println!("box");
        (**self).call(request)
    }
}

trait CloneService<Request>: Service<Request> {}

struct Boxed<Request, Response>(Box<dyn CloneService<Request, Response = Response>>);

impl<Req, Res> Service<Req> for Boxed<Req, Res> {
    type Response = Res;

    fn call(&mut self, request: Req) -> Self::Response {
        self.0.call(request)
    }
}

impl<Req, Res> Boxed<Req, Res> {
    fn call_borrowed(&mut self, request: Req) -> Res {
        let service = &mut self.0;
        service.call(request)
    }
}

struct Offset(u16);

impl Service<u8> for Offset {
    type Response = u16;

    fn call(&mut self, request: u8) -> u16 {
        self.0 += request as u16;
        self.0
    }
}

impl CloneService<u8> for Offset {}

fn main() {
    let mut service = Boxed::<u8, u16>(Box::new(Offset(21)));
    assert_eq!(service.call(19u8), 40);
    assert_eq!(service.call_borrowed(2u8), 42);
}
