use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4};
fn main() {
    let a = SocketAddr::from((IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 80u16));
    let b: SocketAddr = (Ipv6Addr::LOCALHOST, 8080u16).into();
    let c = SocketAddr::from(SocketAddrV4::new(Ipv4Addr::new(10, 0, 0, 2), 1));
    println!("{a} {b} {c}");
    let s = RandomState::new();
    println!("{}", s.hash_one(5u32) == s.hash_one(5u32));
    let t = RandomState::new();
    println!("{}", s.hash_one(5u32) != t.hash_one(5u32));
}
