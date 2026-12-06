use std::ffi::{OsStr, OsString};

fn copy<S: AsRef<OsStr>>(value: S) -> OsString {
    value.as_ref().to_os_string()
}

fn main() {
    let word = OsStr::new("café");
    let mut owned = copy(word);
    owned.push("-copy");
    println!("{} {}", word.to_string_lossy(), owned.to_string_lossy());
}
