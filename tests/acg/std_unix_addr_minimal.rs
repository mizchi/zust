use std::net as inet;
use std::os::unix::net::SocketAddr;

mod os {
    pub mod unix {
        pub mod net {
            pub struct SocketAddr { pub value: u16 }
        }
    }
}

mod standard {
    use std::os;

    pub fn check() {
        let addr = os::unix::net::SocketAddr::from_pathname("local.sock").unwrap();
        assert!(addr.as_pathname().is_some());
    }
}

fn main() {
    let peer: inet::SocketAddr = "127.0.0.1:42".parse().unwrap();
    let local: std::os::unix::net::SocketAddr = SocketAddr::from_pathname("example.sock").unwrap();
    let custom = os::unix::net::SocketAddr { value: 37 };
    standard::check();
    assert_eq!(custom.value, 37);
    println!("{} {} {}", peer, local.is_unnamed(), local.as_pathname().unwrap().display());
}
