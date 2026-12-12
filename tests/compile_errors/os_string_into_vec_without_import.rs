use std::ffi::OsString;

mod sibling {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt as _;

    pub fn take(value: OsString) -> Vec<u8> {
        value.into_vec()
    }
}

fn main() {
    let _ = sibling::take(OsString::from("ok"));
    let _ = OsString::from("error").into_vec();
}
