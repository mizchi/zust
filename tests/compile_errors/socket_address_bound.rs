use std::net::TcpListener;
use std::ops::Deref;

struct Wrapper(String);
impl Deref for Wrapper {
    type Target = String;
    fn deref(&self) -> &Self::Target { &self.0 }
}

fn main() {
    let address = Wrapper(String::from("127.0.0.1:0"));
    let _ = TcpListener::bind(&address);
}
