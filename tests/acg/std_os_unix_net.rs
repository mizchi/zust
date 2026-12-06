use std::io::{ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixDatagram, UnixListener, UnixStream};
use std::path::Path;
use std::thread;
use std::time::Duration;

mod other {
    // (std::net's of the same name, in another module)
    use std::net::SocketAddr;
    pub fn v4() -> SocketAddr {
        "127.0.0.1:80".parse().unwrap()
    }
}

fn kind(a: &std::os::unix::net::SocketAddr) -> &'static str {
    if a.is_unnamed() {
        "unnamed"
    } else if a.as_pathname().is_some() {
        "pathname"
    } else {
        "abstract"
    }
}

fn main() {
    let dir = std::env::temp_dir().join(format!("zust_ux_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    println!("{}", other::v4());

    // (a stream pair)
    let (mut a, mut b) = UnixStream::pair().unwrap();
    a.write_all(b"ping").unwrap();
    let mut buf = [0u8; 4];
    b.read_exact(&mut buf).unwrap();
    println!("{:?}", std::str::from_utf8(&buf).unwrap());
    println!("{} {}", kind(&a.local_addr().unwrap()), kind(&a.peer_addr().unwrap()));
    println!("{:?}", a.local_addr().unwrap());
    println!("{}", format!("{:?}", a).starts_with("UnixStream { fd: "));
    println!("{}", format!("{:?}", a).ends_with(", local: (unnamed), peer: (unnamed) }"));
    println!("{:?} {:?}", a.read_timeout().unwrap(), a.write_timeout().unwrap());
    a.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    println!("{:?}", a.read_timeout().unwrap());
    println!("{:?}", a.set_write_timeout(Some(Duration::ZERO)).unwrap_err().kind());
    a.set_nonblocking(true).unwrap();
    println!("{:?}", (&a).read(&mut buf).unwrap_err().kind() == ErrorKind::WouldBlock);
    a.set_nonblocking(false).unwrap();
    println!("{:?}", a.take_error().unwrap().is_none());
    let a2 = a.try_clone().unwrap();
    (&a2).write_all(b"more").unwrap();
    a.shutdown(Shutdown::Write).unwrap();
    let mut rest = String::new();
    b.read_to_string(&mut rest).unwrap();
    println!("{:?}", rest);
    println!("{}", a.as_fd().as_raw_fd() == a.as_raw_fd());

    datagram_pair();
    bound_sockets(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
}

fn datagram_pair() {
    let (p1, p2) = UnixDatagram::pair().unwrap();
    let mut big = [0u8; 16];
    p1.send(b"pair").unwrap();
    println!("{}", p2.recv(&mut big).unwrap());
    println!("{}", format!("{:?}", p1).starts_with("UnixDatagram { fd: "));
    p2.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
    println!("{:?}", matches!(p2.recv(&mut big).unwrap_err().kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut));
    p1.shutdown(Shutdown::Both).unwrap();
    println!("{:?}", p1.take_error().unwrap().is_none());
    let pc = p1.try_clone().unwrap();
    let raw = pc.as_raw_fd();
    let owned: OwnedFd = pc.into();
    let again = UnixDatagram::from(owned);
    let raw2 = again.into_raw_fd();
    let again = unsafe { UnixDatagram::from_raw_fd(raw2) };
    println!("{} {}", raw == raw2, kind(&again.local_addr().unwrap()));
}

fn bound_sockets(dir: &Path) {
    let path = dir.join("s.sock");

    // Address construction and formatting do not require a socket.
    let addr = SocketAddr::from_pathname(&path).unwrap();
    let e = SocketAddr::from_pathname("a\0b").unwrap_err();
    println!("{:?} {}", e.kind(), e);
    let long = "x".repeat(108);
    let e = SocketAddr::from_pathname(&long).unwrap_err();
    println!("{:?} {}", e.kind(), e);
    println!("{}", SocketAddr::from_pathname("x".repeat(107)).is_ok());
    let abs = SocketAddr::from_abstract_name(format!("zust-ux-{}\t\"q\"\x01", std::process::id())).unwrap();
    println!("{} {:?}", kind(&abs), abs.as_pathname());
    let shown = format!("{:?}", abs);
    println!("{} {}", shown.starts_with("\"zust-ux-"), shown.ends_with("\\t\\\"q\\\"\\x01\" (abstract)"));
    println!("{:?}", addr.as_abstract_name());
    let e = SocketAddr::from_abstract_name([b'n'; 108]).unwrap_err();
    println!("{:?} {}", e.kind(), e);
    let copy = abs.clone();
    println!("{}", copy.as_abstract_name() == abs.as_abstract_name());

    // (a listener on a path)
    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        // Linux sandboxes can deny socket(AF_UNIX) with EPERM while allowing socketpair.
        // The comparison harness expects both binaries to print the same marker if this happens.
        Err(e) if e.raw_os_error() == Some(1) => {
            println!("bound Unix sockets unavailable: EPERM");
            return;
        }
        Err(e) => panic!("UnixListener::bind failed: {e}"),
    };
    let la = listener.local_addr().unwrap();
    println!("{} {}", kind(&la), la.as_pathname().unwrap() == path.as_path());
    println!("{}", format!("{:?}", la).ends_with("s.sock\" (pathname)"));
    println!("{}", format!("{:?}", listener).contains(", local: \""));
    let server = thread::spawn(move || {
        let mut out = Vec::new();
        let (mut s, peer) = listener.accept().unwrap();
        out.push(format!("server: peer {}", kind(&peer)));
        let mut line = [0u8; 5];
        s.read_exact(&mut line).unwrap();
        out.push(format!("server got {:?}", std::str::from_utf8(&line).unwrap()));
        s.write_all(b"world").unwrap();
        drop(s);
        for (i, c) in listener.incoming().enumerate() {
            let mut c = c.unwrap();
            let mut one = [0u8; 1];
            c.read_exact(&mut one).unwrap();
            out.push(format!("server conn {} {}", i, one[0]));
            if i == 1 {
                break;
            }
        }
        out
    });
    let mut c = UnixStream::connect(&path).unwrap();
    println!("{} {}", kind(&c.local_addr().unwrap()), kind(&c.peer_addr().unwrap()));
    c.write_all(b"hello").unwrap();
    let mut reply = String::new();
    c.read_to_string(&mut reply).unwrap();
    println!("{:?}", reply);
    let c2 = UnixStream::connect_addr(&addr).unwrap();
    (&c2).write_all(&[7]).unwrap();
    let c3 = UnixStream::connect(path.to_str().unwrap()).unwrap();
    (&c3).write_all(&[9]).unwrap();
    for line in server.join().unwrap() {
        println!("{line}");
    }
    // (the listener is closed, its path is still there)
    let e = UnixStream::connect(&path).unwrap_err();
    println!("{:?}", e.kind());
    let e = UnixListener::bind(&path).unwrap_err();
    println!("{:?}", e.kind());
    std::fs::remove_file(&path).unwrap();
    let e = UnixStream::connect(&path).unwrap_err();
    println!("{:?}", e.kind());

    // (a listener on an abstract address)
    let al = UnixListener::bind_addr(&abs).unwrap();
    let back = al.local_addr().unwrap();
    println!("{} {}", kind(&back), back.as_abstract_name() == abs.as_abstract_name());
    let ac = UnixStream::connect_addr(&abs).unwrap();
    let (mut as_, _) = al.accept().unwrap();
    (&ac).write_all(b"abs").unwrap();
    let mut three = [0u8; 3];
    as_.read_exact(&mut three).unwrap();
    println!("{:?}", std::str::from_utf8(&three).unwrap());

    // (datagrams)
    let dpath = dir.join("d.sock");
    let d1 = UnixDatagram::bind(&dpath).unwrap();
    let d2 = UnixDatagram::unbound().unwrap();
    println!("{} {}", kind(&d1.local_addr().unwrap()), kind(&d2.local_addr().unwrap()));
    println!("{}", d2.send_to(b"dgram", &dpath).unwrap());
    let mut big = [0u8; 16];
    let (n, from) = d1.recv_from(&mut big).unwrap();
    println!("{} {:?} {}", n, std::str::from_utf8(&big[..n]).unwrap(), kind(&from));
    d2.connect(&dpath).unwrap();
    println!("{} {}", d2.send(b"two").unwrap(), kind(&d2.peer_addr().unwrap()));
    println!("{}", d1.recv(&mut big).unwrap());
    let daddr = SocketAddr::from_pathname(&dpath).unwrap();
    println!("{}", d2.send_to_addr(b"three", &daddr).unwrap());
    let (n, _) = d1.recv_from(&mut big).unwrap();
    println!("{}", n);
    let e = UnixDatagram::bind(&dpath).unwrap_err();
    println!("{:?}", e.kind());
    let owned: OwnedFd = c3.into();
    let c3 = UnixStream::from(owned);
    println!("{}", kind(&c3.local_addr().unwrap()));
}
