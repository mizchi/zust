use std::io::{self, Read};
struct Limited<'a> {
    inner: io::Take<&'a [u8]>,
}
fn limited(data: &[u8], n: u64) -> io::Take<&[u8]> {
    data.take(n)
}
fn main() -> io::Result<()> {
    let data = b"hello world";
    let mut l = Limited { inner: limited(data, 7) };
    let mut s = String::new();
    l.inner.read_to_string(&mut s)?;
    println!("{s:?} {}", l.inner.limit());
    let rest: &[u8] = &data[6..];
    let mut t: std::io::Take<&[u8]> = rest.take(3);
    let mut v = Vec::new();
    t.read_to_end(&mut v)?;
    t.set_limit(10);
    t.read_to_end(&mut v)?;
    println!("{:?} {}", String::from_utf8_lossy(&v), t.into_inner().len());
    Ok(())
}
