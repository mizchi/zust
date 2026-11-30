// `io::Error::other` / `io::Error::new` in a program that formats nothing itself: their bodies format the payload
fn main() {
    let e = std::io::Error::other("x");
    let f = std::io::Error::new(e.kind(), "y");
    std::process::exit(if e.kind() == f.kind() { 3 } else { 4 });
}
