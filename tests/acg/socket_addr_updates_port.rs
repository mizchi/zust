use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};

fn main() {
    let mut v4 = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 1));
    v4.set_port(8080);
    println!("{} {}", v4.ip(), v4.port());

    let mut v6 = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::LOCALHOST, 2, 3, 4));
    v6.set_port(8443);
    if let SocketAddr::V6(v6) = v6 {
        println!("{} {} {} {}", v6.ip(), v6.port(), v6.flowinfo(), v6.scope_id());
    }
}
