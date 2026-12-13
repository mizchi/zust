trait Service<Request> {
    type Response;
}

trait CloneService<Request>: Service<Request> {
    fn clone_box(&self) -> Box<dyn CloneService<Request, Response = Self::Response>>;
    fn tag(&self) -> u16;
}

type Reply<T> = Option<T>;

struct Counter(u16);

impl Service<u8> for Counter {
    type Response = Option<u16>;
}

impl CloneService<u8> for Counter {
    fn clone_box(&self) -> Box<dyn CloneService<u8, Response = Option<u16>>> {
        Box::new(Counter(self.0 + 1))
    }

    fn tag(&self) -> u16 {
        self.0
    }
}

fn clone_bound(
    object: &dyn CloneService<u8, Response = Option<u16>>,
) -> Box<dyn CloneService<u8, Response = Option<u16>>> {
    object.clone_box()
}

fn clone_alias(
    object: &dyn CloneService<u8, Response = Reply<u16>>,
) -> Box<dyn CloneService<u8, Response = Reply<u16>>> {
    object.clone_box()
}

fn main() {
    let object = clone_bound(&Counter(40));
    assert_eq!(object.tag(), 41);
    assert_eq!(clone_bound(&*object).tag(), 42);
    assert_eq!(clone_alias(&Counter(41)).tag(), 42);
}
