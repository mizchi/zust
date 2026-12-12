use std::ffi::OsString;

mod paths {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt as _;

    trait Bytes {
        fn take(self) -> Vec<u8>;
    }

    impl Bytes for OsString {
        fn take(self) -> Vec<u8> {
            self.into_vec()
        }
    }

    pub fn from_method(value: OsString) -> Vec<u8> {
        value.take()
    }

    pub fn from_parameter(value: OsString) -> Vec<u8> {
        value.into_vec()
    }
}

fn main() {
    let path = paths::from_method(OsString::from("path"));
    let text = paths::from_parameter(OsString::from("text"));
    assert_eq!(path.as_slice(), b"path");
    assert_eq!(text.as_slice(), b"text");
    {
        use std::os::unix::ffi::OsStringExt as _;
        let bytes = OsString::from("block").into_vec();
        assert_eq!(bytes.as_slice(), b"block");
    }
}
