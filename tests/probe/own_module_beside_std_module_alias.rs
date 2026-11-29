// The program's `mod error` with its own `Error`, beside `use std::error;` inside it (#254 review): outside, the path
// `error::Error` is the module's enum; inside, `error::Error` is std's trait
mod error {
    use std::error;
    use std::fmt;

    #[derive(Debug)]
    pub enum Error {
        Bad(u8),
    }

    impl fmt::Display for Error {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            match self {
                Error::Bad(n) => write!(f, "bad {}", n),
            }
        }
    }

    impl error::Error for Error {}
}

fn make() -> Result<(), error::Error> {
    Err(error::Error::Bad(3))
}

fn main() {
    let e = make().unwrap_err();
    println!("{} {:?}", e, e);
    let b: Box<dyn std::error::Error> = Box::new(error::Error::Bad(4));
    println!("{}", b);
}
