// A struct's `from` overloads chosen by the source's type: `.into()` / `From::from` / `T::from(x)` with a program's
// own `impl From<X> for String` / `Vec<u8>` / `PathBuf` beside std's (clap_builder's builder/os_str.rs, str.rs and
// value_parser.rs), also through a std path to an alias (`std::ffi::OsString::from`) and `Self::Value::from`
use std::path::PathBuf;

pub struct Str {
    name: String,
}
impl From<Str> for String {
    fn from(name: Str) -> Self {
        name.name
    }
}
impl From<Str> for Vec<u8> {
    fn from(name: Str) -> Self {
        String::from(name).into()
    }
}

pub struct OsStr {
    name: String,
}
impl From<OsStr> for std::ffi::OsString {
    fn from(name: OsStr) -> Self {
        name.name.into()
    }
}
impl From<OsStr> for PathBuf {
    fn from(name: OsStr) -> Self {
        std::ffi::OsString::from(name).into()
    }
}

trait Parser {
    type Value;
    fn parse(&self, v: std::ffi::OsString) -> Self::Value;
}
struct P;
impl Parser for P {
    type Value = PathBuf;
    fn parse(&self, value: std::ffi::OsString) -> Self::Value {
        Self::Value::from(value)
    }
}

fn main() {
    let v: Vec<u8> = Str { name: "ab".into() }.into();
    let p: PathBuf = OsStr { name: "x/y".into() }.into();
    println!("{:?} {:?}", v, p);
    // (std's impls beside the program's own)
    let s = String::from("s");
    let b: Vec<u8> = s.into();
    let c: Vec<u8> = Vec::from("c");
    let d: Vec<u8> = From::from(String::from("d"));
    println!("{:?} {:?} {:?}", b, c, d);
    let o = std::ffi::OsString::from("o");
    let q: PathBuf = std::ffi::OsString::from("q/r").into();
    println!("{:?} {:?} {:?}", o, q, P.parse("a/b".into()));
    let w: String = From::from(Str { name: "w".into() });
    println!("{w} {:?}", PathBuf::from(OsStr { name: "z".into() }));
}
