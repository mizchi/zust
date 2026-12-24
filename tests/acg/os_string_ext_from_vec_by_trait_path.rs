use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
fn f(bytes: &[u8]) -> Option<OsString> {
    if bytes.is_empty() { None } else { Some(OsStringExt::from_vec(bytes.to_vec())) }
}
fn main() {
    println!("{:?} {:?}", f(b"/home/x"), f(b""));
    let s: OsString = OsStringExt::from_vec(vec![b'a']);
    let v = s.clone().into_vec();
    println!("{:?} {:?} {:?}", s, v, OsString::from_vec(vec![b'z']));
}
