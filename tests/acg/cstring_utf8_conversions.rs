use std::borrow::Cow;
use std::ffi::{CStr, CString};

fn kind(text: Cow<'_, str>) -> &'static str {
    match text {
        Cow::Borrowed(_) => "borrowed",
        Cow::Owned(_) => "owned",
    }
}

fn main() {
    let plain = c"café";
    let invalid = CStr::from_bytes_with_nul(b"caf\xFF\0").unwrap();
    let owned = unsafe { CString::from_vec_unchecked(vec![b'x', b'y']) };
    let empty = unsafe { CString::from_vec_unchecked(Vec::new()) };
    let invalid_owned = unsafe { CString::from_vec_unchecked(vec![0xFFu8]) };
    println!("{} {}", plain.to_string_lossy(), kind(plain.to_string_lossy()));
    println!("{} {}", invalid.to_string_lossy(), kind(invalid.to_string_lossy()));
    println!("{} {:?}", owned.to_str().unwrap(), owned.as_bytes_with_nul());
    println!("{:?} {}", empty.as_bytes_with_nul(), invalid_owned.to_str().is_err());
}
