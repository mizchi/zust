// A str's `try_into()` into a type of the program's by its `impl TryFrom<&str>`, whose target only a later use gives:
// `.ok()`, or `.map_err(..)?` into a let of the type (ureq's rustls.rs `host_bare().try_into().map_err(..)?`)
use std::convert::TryFrom;

#[derive(Debug)]
pub enum ServerName<'a> {
    Dns(&'a str),
    Ip(u8),
}

impl<'a> TryFrom<&'a str> for ServerName<'a> {
    type Error = String;
    fn try_from(s: &'a str) -> Result<Self, Self::Error> {
        if s.is_empty() {
            Err("empty name".to_string())
        } else if let Ok(n) = s.parse::<u8>() {
            Ok(ServerName::Ip(n))
        } else {
            Ok(ServerName::Dns(s))
        }
    }
}

#[derive(Debug)]
enum Error {
    Tls(&'static str),
}

struct Uri {
    host: String,
}

impl Uri {
    fn host_bare(&self) -> &str {
        &self.host
    }
}

fn name(uri: &Uri) -> Result<ServerName<'_>, Error> {
    let name_borrowed: ServerName<'_> = uri
        .host_bare()
        .try_into()
        .map_err(|e| {
            println!("invalid dns name: {}", e);
            Error::Tls("invalid dns name")
        })?;
    Ok(name_borrowed)
}

fn main() {
    println!("{:?}", name(&Uri { host: "example.com".into() }));
    println!("{:?}", name(&Uri { host: String::new() }));
    let s = String::from("7");
    let n: Option<ServerName<'_>> = s.as_str().try_into().ok();
    println!("{:?}", n);
    let m: Result<ServerName<'_>, usize> = "x".try_into().map_err(|e: String| e.len());
    println!("{:?}", m);
}
