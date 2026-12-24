// `[u8]::escape_ascii()`: an iterator of the escaped bytes, a Display of them, and a Debug of its own.
fn main() {
    let name: Vec<u8> = b"a\x01b\"c\xff".to_vec();
    println!("{}", name.escape_ascii());
    println!("{:?}", name.escape_ascii());
    let s = name.escape_ascii().to_string();
    println!("{s} {}", s.len());
    println!("{}", b"x\ny"[..].escape_ascii());
    let b: u8 = 7;
    println!("{}", b.escape_ascii());
    let v: Vec<u8> = b.escape_ascii().collect();
    println!("{:?}", v);
    let s: &[u8] = b"q\t";
    let w: Vec<u8> = s.escape_ascii().collect();
    println!("{:?} {}", w, s.escape_ascii().count());
}
