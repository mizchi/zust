use std::ffi::OsString;

fn main() {
    let mut name = OsString::from("temp-");
    let mut encoded = [0u8; 4];
    name.push('λ'.encode_utf8(&mut encoded));
    name.push('x'.encode_utf8(&mut encoded));

    let mut suffix = String::from(".txt");
    name.push(&mut suffix);
    assert_eq!(name.to_str(), Some("temp-λx.txt"));
    assert_eq!(suffix.as_str(), ".txt");
}
