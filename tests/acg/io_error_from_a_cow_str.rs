// `io::Error::new(kind, message)` with a `Cow<'static, str>` message (whoami's Error::with_invalid_data): std's
// `From<Cow<'a, str>> for Box<dyn Error + Send + Sync + 'a>`.
use std::borrow::Cow;
use std::io;

fn invalid(message: impl Into<Cow<'static, str>>) -> io::Error {
    let message = message.into();
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn main() {
    let a = invalid("parsing failed");
    let b = invalid(format!("bad byte {}", 7));
    println!("{} {:?} / {} {:?}", a, a.kind(), b, b.kind());
    let c: Box<dyn std::error::Error + Send + Sync> = Cow::Borrowed("boxed").into();
    println!("{} {:?}", c, c.to_string());
}
