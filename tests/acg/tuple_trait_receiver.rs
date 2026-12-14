use std::net::ToSocketAddrs;

mod alternative {
    trait Alternative {
        fn to_socket_addrs(&self, increment: u16) -> u16;
    }

    impl Alternative for (&str, u16) {
        fn to_socket_addrs(&self, increment: u16) -> u16 { self.1 + increment }
    }

    pub fn offset() -> u16 { ("local", 4u16).to_socket_addrs(7) }
}

fn main() {
    let addr = ("127.0.0.1", 0).to_socket_addrs().unwrap().next().unwrap();
    assert!(addr.ip().is_loopback());
    println!("{} {}", addr.port(), alternative::offset());
}
