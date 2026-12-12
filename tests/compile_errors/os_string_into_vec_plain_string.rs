use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt as _;

fn main() {
    let _ = OsString::from("ok").into_vec();
    let _ = String::from("error").into_vec();
}
