use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
fn main() {
    let s = OsString::from_vec(vec![98u8, 0xff]);
    let invalid: OsString = s.into_string().unwrap_err();
    println!("{:?}", invalid.into_vec());
    let valid = OsString::from_vec(vec![97, 98]);
    println!("{}", valid.into_string().unwrap());
}
