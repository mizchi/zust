trait Handler<T> {
    fn run(self, req: u32) -> String;
}

impl<F: FnOnce() -> R, R: ToString> Handler<()> for F {
    fn run(self, req: u32) -> String {
        format!("{}-{}", self().to_string(), req)
    }
}

impl<F: FnOnce(u32) -> u32> Handler<u32> for F {
    fn run(self, req: u32) -> String {
        format!("{}", self(req))
    }
}

fn main() {
    println!("{}", Handler::run(|| 'e', 2));
    println!("{}", Handler::<()>::run(|| 'c', 3));
}
