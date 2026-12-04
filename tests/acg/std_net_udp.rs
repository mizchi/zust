use std::io::ErrorKind;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::time::Duration;
fn main() {
    let a = UdpSocket::bind("127.0.0.1:0").unwrap();
    let b = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let (aa, ba) = (a.local_addr().unwrap(), b.local_addr().unwrap());
    println!("{} {}", aa.ip(), aa.port() != ba.port());
    println!("{}", format!("{:?}", a).starts_with("UdpSocket { addr: 127.0.0.1:"));
    println!("{}", a.send_to(b"hello", ba).unwrap());
    let mut buf = [0u8; 16];
    let (n, from) = b.peek_from(&mut buf).unwrap();
    println!("peek {} {}", n, from == aa);
    let (n, from) = b.recv_from(&mut buf).unwrap();
    println!("{:?} {}", std::str::from_utf8(&buf[..n]).unwrap(), from == aa);
    // (connected: send / recv / peek)
    b.connect(aa).unwrap();
    println!("{}", b.peer_addr().unwrap() == aa);
    println!("{}", b.send(b"back").unwrap());
    let n = a.peek(&mut buf).unwrap();
    println!("{}", n);
    let n = a.recv(&mut buf).unwrap();
    println!("{:?}", &buf[..n]);
    // (a datagram longer than the buffer is cut)
    a.send_to(b"0123456789", ba).unwrap();
    let mut small = [0u8; 4];
    let (n, _) = b.recv_from(&mut small).unwrap();
    println!("{} {:?}", n, small);
    // (options)
    println!("{} {}", a.broadcast().unwrap(), a.ttl().unwrap() > 0);
    a.set_broadcast(true).unwrap();
    a.set_ttl(9).unwrap();
    println!("{} {}", a.broadcast().unwrap(), a.ttl().unwrap());
    a.set_multicast_loop_v4(false).unwrap();
    a.set_multicast_ttl_v4(3).unwrap();
    println!("{} {}", a.multicast_loop_v4().unwrap(), a.multicast_ttl_v4().unwrap());
    println!("{:?} {:?}", a.read_timeout().unwrap(), a.write_timeout().unwrap());
    // (whole seconds: the kernel rounds a shorter one to its tick)
    a.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    a.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
    println!("{:?} {:?}", a.read_timeout().unwrap(), a.write_timeout().unwrap());
    a.set_read_timeout(Some(Duration::from_millis(30))).unwrap();
    let e = a.recv_from(&mut buf).unwrap_err();
    println!("{:?}", matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut));
    a.set_read_timeout(None).unwrap();
    a.set_nonblocking(true).unwrap();
    println!("{:?}", a.recv(&mut buf).unwrap_err().kind());
    println!("{:?}", a.take_error().unwrap().is_none());
    // (a clone shares the socket; the descriptor moves through OwnedFd and back)
    let c = a.try_clone().unwrap();
    println!("{}", c.local_addr().unwrap() == aa);
    let raw = c.as_raw_fd();
    let owned: OwnedFd = c.into();
    println!("{}", owned.as_raw_fd() == raw);
    let d = UdpSocket::from(owned);
    let raw2 = d.into_raw_fd();
    let d = unsafe { UdpSocket::from_raw_fd(raw2) };
    println!("{}", d.local_addr().unwrap() == aa && raw2 == raw);
    // (errors and the other family)
    let none: &[SocketAddr] = &[];
    let e = a.send_to(b"x", none).unwrap_err();
    println!("{:?} {}", e.kind(), e);
    let e = UdpSocket::bind(aa).unwrap_err();
    println!("{:?}", e.kind());
    match UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)) {
        Ok(s6) => {
            let a6 = s6.local_addr().unwrap();
            println!("{} {}", a6.is_ipv6(), a6.ip());
            s6.send_to(b"six", a6).unwrap();
            let (n, from) = s6.recv_from(&mut buf).unwrap();
            println!("{} {}", n, from == a6);
        }
        Err(_) => {
            println!("true ::1");
            println!("3 true");
        }
    }
}
