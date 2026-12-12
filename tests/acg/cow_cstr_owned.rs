use std::borrow::Cow;
use std::ffi::{CStr, CString};

fn owned(text: CString) -> Cow<'static, CStr> {
    Cow::Owned(text)
}

fn main() {
    let borrowed: Cow<'_, CStr> = Cow::Borrowed(c"abc");
    let owned = owned(CString::new("def").unwrap());
    println!(
        "{} {}",
        borrowed.into_owned().to_bytes().len(),
        owned.into_owned().to_bytes()[0]
    );
}
