use std::io::{self, Read};
fn chain<'a>(base: Box<dyn Read + 'a>, wrap: bool) -> Box<dyn Read + 'a> {
    if wrap { Box::new(base.take(5)) } else { base }
}
fn main() -> io::Result<()> {
    let data = b"hello world".to_vec();
    let mut slice = data.as_slice();
    let base: Box<dyn Read> = Box::new(&mut slice);
    let r = chain(base, false);
    let mut out = Vec::new();
    r.take(8).read_to_end(&mut out)?;
    println!("{:?}", String::from_utf8_lossy(&out));
    let mut out2 = String::new();
    chain(Box::new(&data[..]), true).read_to_string(&mut out2)?;
    println!("{out2:?}");
    Ok(())
}
