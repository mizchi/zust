use std::io;
fn collect(mut r: impl io::Read, size: Option<u64>) -> io::Result<usize> {
    let mut bytes = if let Some(n) = size {
        Vec::with_capacity(n as usize)
    } else {
        Vec::new()
    };
    io::copy(&mut r, &mut bytes)?;
    Ok(bytes.len())
}
fn main() {
    println!("{}", collect(&b"abc"[..], Some(5)).unwrap());
}
