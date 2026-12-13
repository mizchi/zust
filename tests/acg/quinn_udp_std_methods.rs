use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::Duration;

const MAPPED: Ipv6Addr = Ipv4Addr::new(192, 0, 2, 1).to_ipv6_mapped();

fn main() {
    let delay = Duration::from_millis(1750);
    let twice = 2 * delay;
    let three_times = 3u32 * delay;
    println!("{} {}", twice.as_millis(), three_times.as_millis());

    let mapped = Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0xc000, 0x0201);
    assert_eq!(MAPPED, mapped);
    for address in [Ipv4Addr::UNSPECIFIED, Ipv4Addr::LOCALHOST, Ipv4Addr::BROADCAST] {
        assert_eq!(address.to_ipv6_mapped().to_ipv4_mapped(), Some(address));
    }
    assert_eq!(mapped.to_ipv4_mapped(), Some(Ipv4Addr::new(192, 0, 2, 1)));
    assert_eq!(Ipv6Addr::LOCALHOST.to_ipv4_mapped(), None);
    assert_eq!(Ipv6Addr::UNSPECIFIED.to_ipv4_mapped(), None);
    assert_eq!(
        Ipv6Addr::new(0, 0, 0, 0, 0, 0, 0xc000, 0x0201).to_ipv4_mapped(),
        None
    );
    println!("{}", mapped.to_ipv4_mapped().unwrap());
}
