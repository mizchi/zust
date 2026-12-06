#[derive(Debug)]
struct Error<'a>(&'a str);

macro_rules! propagate {
    ($result:expr) => {
        match $result {
            Ok(value) => value,
            Err(error) => return Err(error),
        }
    };
}

fn invalid_utf8(_: std::str::Utf8Error) -> Error<'static> {
    Error("invalid utf8")
}

fn length(bytes: Vec<u8>, fallback: &str) -> Result<usize, Error<'_>> {
    let text = propagate!(std::str::from_utf8(&bytes).map_err(invalid_utf8));
    let mut fields = text.splitn(2, ':');
    let _ = fields.next();
    let last = propagate!(fields.next().ok_or_else(|| Error(fallback)));
    Ok(last.len())
}

fn main() {
    println!("{}", length(b"key:value".to_vec(), "missing").unwrap());
    println!("{}", length(b"key".to_vec(), "missing").unwrap_err().0);
    println!("{}", length(vec![255], "missing").unwrap_err().0);
}
