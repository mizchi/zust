// A module's enum variant written inside `assert!` / `assert_eq!` picks the `From` overload it fits.
use std::io;

mod k {
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub enum Kind {
        X,
        Y,
    }
}

struct A;
struct E(u8);

impl From<A> for E {
    fn from(_: A) -> E {
        E(1)
    }
}

impl From<k::Kind> for E {
    fn from(kind: k::Kind) -> E {
        E(if kind == k::Kind::Y { 3 } else { 2 })
    }
}

impl E {
    fn get(&self) -> u8 {
        self.0
    }
}

fn main() {
    assert!(E::from(k::Kind::Y).get() == 3);
    assert!(E::from(k::Kind::Y).0 == 3);
    assert_eq!(E::from(k::Kind::X).get(), 2);
    assert_eq!(E::from(A).get(), 1);
    assert!(io::Error::from(io::ErrorKind::Interrupted).into_inner().is_none());
    assert_eq!(io::Error::from(io::ErrorKind::NotFound).kind(), io::ErrorKind::NotFound);
    println!("{} {}", E::from(k::Kind::X).get(), io::Error::from(io::ErrorKind::Other));
}
