use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const V4_ZERO: bool = IpAddr::V4(Ipv4Addr::UNSPECIFIED).is_unspecified();
const V6_ZERO: bool = IpAddr::V6(Ipv6Addr::UNSPECIFIED).is_unspecified();
const V6_LOCAL: bool = IpAddr::V6(Ipv6Addr::LOCALHOST).is_unspecified();

fn unspecified(address: IpAddr) -> bool {
    address.is_unspecified()
}

fn main() {
    assert!(V4_ZERO);
    assert!(V6_ZERO);
    assert!(!V6_LOCAL);
    assert!(unspecified(IpAddr::V4(Ipv4Addr::UNSPECIFIED)));
    assert!(unspecified(IpAddr::V6(Ipv6Addr::UNSPECIFIED)));
    assert!(!unspecified(IpAddr::V4(Ipv4Addr::LOCALHOST)));
    assert!(!unspecified(IpAddr::V6(Ipv6Addr::from_bits(1 << 127))));
}
