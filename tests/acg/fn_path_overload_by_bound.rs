// An overloaded fn passed by its path where a closure-trait bound gives its parameter: the impl the parameter fits
// (openssl-probe's `env::var_os(name).map(PathBuf::from)`)
use std::path::PathBuf;

struct P(u32);
impl From<&str> for P {
    fn from(s: &str) -> P {
        P(s.len() as u32)
    }
}
impl From<String> for P {
    fn from(s: String) -> P {
        P(s.len() as u32 + 100)
    }
}

fn ap<F: FnOnce(String) -> P>(f: F) -> u32 {
    let s = String::from("ab");
    f(s).0
}

fn main() {
    println!("{}", ap(P::from));
    let a = Some(String::from("ab")).map(P::from).map(|p| p.0);
    let b = Some("abc").map(P::from).map(|p| p.0);
    println!("{:?} {:?}", a, b);
    let c: Option<PathBuf> = Some(String::from("/")).map(PathBuf::from);
    println!("{:?}", c.map(|p| p.exists()));
    let d = std::env::var_os("ZUST_NO_SUCH_VAR").map(PathBuf::from).filter(|p| p.exists());
    println!("{:?}", d.is_some());
}
