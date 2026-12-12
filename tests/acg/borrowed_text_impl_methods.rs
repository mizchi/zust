mod paths {
    use std::borrow::Cow;
    use std::ffi::{CStr, CString, OsStr};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    pub trait Arg {
        fn as_cow_c_str(&self) -> Cow<'_, CStr> {
            Cow::Owned(CString::new("default").unwrap())
        }

        fn into_c_str<'a>(self) -> Cow<'a, CStr>
        where
            Self: 'a;
    }

    impl Arg for &str {
        fn into_c_str<'a>(self) -> Cow<'a, CStr>
        where
            Self: 'a,
        {
            Cow::Owned(CString::new("str").unwrap())
        }
    }

    impl Arg for &OsStr {
        fn as_cow_c_str(&self) -> Cow<'_, CStr> {
            self.into_c_str()
        }

        fn into_c_str<'a>(self) -> Cow<'a, CStr>
        where
            Self: 'a,
        {
            Cow::Owned(CString::new(self.as_bytes()).unwrap())
        }
    }

    impl Arg for &Path {
        fn into_c_str<'a>(self) -> Cow<'a, CStr>
        where
            Self: 'a,
        {
            Cow::Owned(CString::new("path").unwrap())
        }
    }
}

use std::ffi::OsStr;
use paths::Arg;

fn main() {
    assert_eq!(OsStr::new("os").as_cow_c_str().to_bytes(), b"os");
}
