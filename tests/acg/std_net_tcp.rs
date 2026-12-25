use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::os::fd::{AsFd, AsRawFd};
use std::thread;
use std::time::Duration;
fn main() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    println!("{} {}", addr.ip(), addr.port() != 0);
    println!("{}", format!("{:?}", listener).starts_with("TcpListener { addr: 127.0.0.1:"));
    // (the server's lines are printed after the join: the two threads' output would interleave)
    let server = thread::spawn(move || {
        let mut out = Vec::new();
        let (mut s, peer) = listener.accept().unwrap();
        out.push(format!("server: peer is loopback {}", peer.ip().is_loopback()));
        let mut reader = BufReader::new(s.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        out.push(format!("server got {:?}", line));
        s.write_all(b"pong\n").unwrap();
        let mut rest = Vec::new();
        reader.read_to_end(&mut rest).unwrap();
        out.push(format!("server rest {:?}", String::from_utf8(rest).unwrap()));
        s.write_all(b"bye").unwrap();
        drop(reader);
        drop(s);
        for (i, conn) in listener.incoming().enumerate() {
            let mut c = conn.unwrap();
            let mut b = [0u8; 1];
            let n = c.read(&mut b).unwrap();
            out.push(format!("server conn {} read {} {}", i, n, b[0]));
            if i == 1 {
                break;
            }
            c.write_all(&b).unwrap();
        }
        out
    });
    let mut c = TcpStream::connect(addr).unwrap();
    println!("{}", c.peer_addr().unwrap() == addr);
    println!("{}", c.local_addr().unwrap().ip() == Ipv4Addr::LOCALHOST);
    println!("{}", c.as_fd().as_raw_fd() == c.as_raw_fd());
    c.set_nodelay(true).unwrap();
    println!("nodelay {}", c.nodelay().unwrap());
    println!("ttl {}", c.ttl().unwrap() > 0);
    println!("timeouts {:?} {:?}", c.read_timeout().unwrap(), c.write_timeout().unwrap());
    c.set_read_timeout(Some(Duration::from_millis(1500))).unwrap();
    println!("{:?}", c.read_timeout().unwrap());
    let zero = c.set_read_timeout(Some(Duration::ZERO)).unwrap_err();
    println!("{:?} {}", zero.kind(), zero);
    c.set_read_timeout(None).unwrap();
    c.write_all(b"ping\n").unwrap();
    let mut buf = [0u8; 5];
    let n = c.peek(&mut buf).unwrap();
    println!("peek {}", n > 0);
    c.read_exact(&mut buf).unwrap();
    println!("client got {:?}", std::str::from_utf8(&buf).unwrap());
    (&c).write_all(b"tail").unwrap();
    c.shutdown(Shutdown::Write).unwrap();
    let mut s = String::new();
    (&c).read_to_string(&mut s).unwrap();
    println!("client end {:?}", s);
    println!("{:?}", c.take_error().unwrap().is_none());
    println!("{}", format!("{:?}", c).starts_with("TcpStream { addr: 127.0.0.1:"));
    drop(c);
    // (the address forms)
    let by_tuple = TcpStream::connect(("127.0.0.1", addr.port())).unwrap();
    (&by_tuple).write_all(&[7]).unwrap();
    // A completed connect does not guarantee acceptance order. Wait
    // until the server has read the first byte before connecting again.
    let mut ack = [0u8; 1];
    (&by_tuple).read_exact(&mut ack).unwrap();
    assert_eq!(ack, [7]);
    let text = format!("localhost:{}", addr.port());
    let found: Vec<SocketAddr> = text.to_socket_addrs().unwrap().collect();
    println!("resolved {}", found.iter().any(|a| a.port() == addr.port()));
    let by_timeout = TcpStream::connect_timeout(&addr, Duration::from_secs(5)).unwrap();
    (&by_timeout).write_all(&[9]).unwrap();
    for line in server.join().unwrap() {
        println!("{line}");
    }
    // (nothing listens there any more)
    let e = TcpStream::connect(addr).unwrap_err();
    println!("{:?} {:?}", e.kind(), e.raw_os_error());
    let e = TcpStream::connect("127.0.0.1").unwrap_err();
    println!("{:?} {}", e.kind(), e);
    let e = TcpStream::connect("127.0.0.1:port").unwrap_err();
    println!("{:?} {}", e.kind(), e);
    let e = TcpStream::connect_timeout(&addr, Duration::ZERO).unwrap_err();
    println!("{:?} {} {:?}", e.kind(), e, e);
    let none: &[SocketAddr] = &[];
    let e = TcpStream::connect(none).unwrap_err();
    println!("{:?} {}", e.kind(), e);
    // (non-blocking accept)
    let l2 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    l2.set_nonblocking(true).unwrap();
    println!("{:?}", l2.accept().unwrap_err().kind() == ErrorKind::WouldBlock);
    let again = TcpListener::bind(l2.local_addr().unwrap()).unwrap_err();
    println!("{:?}", again.kind());
}
