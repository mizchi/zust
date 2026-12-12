use std::borrow::Cow;
use std::ffi::{CStr, CString};

fn owned(text: CString) -> Cow<'static, CStr> {
    Cow::Owned(text)
}

fn first_byte(value: &Cow<'_, CStr>) -> u8 {
    let view: &CStr = std::borrow::Borrow::borrow(value);
    view.to_bytes()[0]
}

fn main() {
    let borrowed: Cow<'_, CStr> = Cow::Borrowed(c"abc");
    let owned = owned(CString::new("def").unwrap());
    println!("{} {}", first_byte(&borrowed), first_byte(&owned));
    println!(
        "{} {}",
        borrowed.into_owned().to_bytes().len(),
        owned.into_owned().to_bytes()[0]
    );
}
