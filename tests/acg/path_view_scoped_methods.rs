mod internal {
    use std::borrow::Cow;
    use std::ffi::{OsStr, OsString};

    pub trait Arg {
        fn to_string_lossy(&self) -> Cow<'_, str>;
    }
    impl Arg for &OsStr {
        fn to_string_lossy(&self) -> Cow<'_, str> {
            OsStr::to_string_lossy(self)
        }
    }
    impl Arg for &OsString {
        fn to_string_lossy(&self) -> Cow<'_, str> {
            self.as_os_str().to_string_lossy()
        }
    }
}
use internal::Arg;
use std::ffi::{OsStr, OsString};
fn main() {
    println!(
        "{} {}",
        Arg::to_string_lossy(&OsStr::new("s")),
        Arg::to_string_lossy(&&OsString::from("o"))
    );
}
