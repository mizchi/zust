mod internal {
    use std::ffi::CString;

    pub trait Arg {
        fn as_str(&self) -> Result<&str, ()>;
        fn convert(&self) -> CString;
    }

    impl Arg for String {
        fn as_str(&self) -> Result<&str, ()> {
            Ok("other")
        }
        fn convert(&self) -> CString {
            CString::new(String::as_str(self)).unwrap()
        }
    }

    impl Arg for &String {
        fn as_str(&self) -> Result<&str, ()> {
            Ok("another")
        }
        fn convert(&self) -> CString {
            CString::new(String::as_str(self)).unwrap()
        }
    }
}
use internal::Arg;
fn main() {
    let value = String::from("input");
    let converted = Arg::convert(&&value);
    println!(
        "{:?} {}",
        converted.as_bytes(),
        <String as Arg>::as_str(&value).unwrap()
    );
}
