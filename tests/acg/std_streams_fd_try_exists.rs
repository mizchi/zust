// The three streams' descriptors, `io::Read` of the input (empty here), and `Path::try_exists`
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::path::Path;
fn total<R: Read>(mut r: R) -> io::Result<(usize, Vec<u8>)> {
    let mut first = [0u8; 4];
    let n = r.read(&mut first)?;
    let mut rest = Vec::new();
    r.read_to_end(&mut rest)?;
    let mut all = first[..n].to_vec();
    all.extend_from_slice(&rest);
    Ok((n, all))
}
fn main() -> io::Result<()> {
    println!("{} {} {}", io::stdin().as_raw_fd(), io::stdout().as_raw_fd(), io::stderr().as_raw_fd());
    let (n, all) = total(io::stdin())?;
    println!("{n} {:?}", String::from_utf8_lossy(&all));
    println!("{:?} {:?}", Path::new("/").try_exists()?, Path::new("/no/such/file").try_exists()?);
    let e = Path::new("/etc/passwd/x").try_exists();
    println!("{}", e.is_err());
    let owned = Path::new("/tmp").to_owned();
    println!("{}", owned.try_exists()?);
    Ok(())
}
