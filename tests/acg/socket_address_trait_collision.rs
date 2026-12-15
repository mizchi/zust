use std::net::{SocketAddr, ToSocketAddrs};

trait AsyncResolution {
    type Iter;
    fn to_socket_addrs(&self, mode: u8) -> Self::Iter;
}
impl AsyncResolution for str {
    type Iter = u8;

    fn to_socket_addrs(&self, mode: u8) -> Self::Iter {
        mode
    }
}
fn resolve<A: ToSocketAddrs>(addr: A) -> SocketAddr {
    <A as ToSocketAddrs>::to_socket_addrs(&addr).unwrap().next().unwrap()
}
fn main() {
    assert_eq!(<str as AsyncResolution>::to_socket_addrs("host", 7), 7);
    assert_eq!(resolve("127.0.0.1:1234").port(), 1234);
}
